//! Outbound HMAC-SHA256 signed webhook worker with SSRF protection, disabled redirects,
//! and exponential backoff retries.

use std::{
    collections::HashMap,
    net::{IpAddr, SocketAddr},
    sync::{Mutex, OnceLock},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use reqwest::redirect::Policy;
use tokio::sync::watch;
use tracing::{info, warn};

use std::sync::Arc;

use secrecy::ExposeSecret;
use sweeproute_core::ssrf::{
    is_safe_ip, normalize_webhook_host, validate_resolved_ips, validate_webhook_url_with_policy,
};
use sweeproute_core::webhook::sign_webhook;
#[cfg(test)]
use sweeproute_core::webhook::{
    classify_delivery_outcome, next_retry_delay_secs, verify_webhook, DeliveryOutcome,
    MAX_WEBHOOK_ATTEMPTS,
};

use crate::{
    db::NodeDb,
    secrets::{FileSecretProvider, SecretRef},
};

const MAX_PINNED_CLIENTS: usize = 64;

type PinnedClientKey = (String, Vec<SocketAddr>);

fn pinned_client_cache() -> &'static Mutex<HashMap<PinnedClientKey, reqwest::Client>> {
    static CACHE: OnceLock<Mutex<HashMap<PinnedClientKey, reqwest::Client>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Builds the exact signed body for a delivery. The stable event id (the
/// delivery row id) is embedded as `id`/`eventId` so every retry of one
/// logical event is byte-identical and receivers can dedupe on it.
pub fn build_delivery_body(
    event_id: uuid::Uuid,
    event_type: &str,
    payload: &serde_json::Value,
) -> Vec<u8> {
    let mut body = match payload {
        serde_json::Value::Object(map) => map.clone(),
        _ => serde_json::Map::new(),
    };
    body.insert("id".to_string(), serde_json::json!(event_id.to_string()));
    body.insert(
        "eventId".to_string(),
        serde_json::json!(event_id.to_string()),
    );
    body.entry("event".to_string())
        .or_insert_with(|| serde_json::json!(event_type));
    serde_json::to_vec(&serde_json::Value::Object(body)).unwrap_or_default()
}

fn allow_insecure_http_webhooks() -> bool {
    std::env::var("ALLOW_INSECURE_HTTP_WEBHOOKS").is_ok_and(|v| v == "true")
}

/// Validates a webhook URL against SSRF, credentials-in-URL, and cleartext HTTP (unless explicitly opted in).
pub fn is_safe_webhook_url(raw: &str) -> bool {
    is_safe_webhook_url_with_policy(raw, allow_insecure_http_webhooks())
}

pub fn is_safe_webhook_url_with_policy(raw: &str, allow_http: bool) -> bool {
    // Pure policy lives in sweeproute-core (CORE-3, C21.E3); this adapter
    // only maps the node env opt-in onto the core validator.
    validate_webhook_url_with_policy(raw, allow_http).is_ok()
}

/// Builds a redirect-disabled HTTP client pinned exclusively to `pinned_addrs` for `host`,
/// eliminating validate-then-re-resolve DNS-rebinding TOCTOU while preserving TLS SNI verification.
pub fn build_pinned_client(
    host: &str,
    pinned_addrs: &[SocketAddr],
) -> Result<reqwest::Client, String> {
    let mut builder = reqwest::Client::builder()
        .timeout(Duration::from_secs(8))
        // An env-configured proxy would resolve/connect itself and defeat
        // the IP pin entirely; webhook dispatch must connect directly.
        .no_proxy()
        .redirect(Policy::none());
    // Literal IP URLs bypass DNS already; only pin hostname resolutions.
    // Register both spellings so a cached client pins either URL form.
    let normalized = normalize_webhook_host(host);
    if normalized
        .trim_matches(['[', ']'])
        .parse::<IpAddr>()
        .is_err()
    {
        builder = builder
            .resolve_to_addrs(&normalized, pinned_addrs)
            .resolve_to_addrs(&format!("{normalized}."), pinned_addrs);
    }
    builder
        .build()
        .map_err(|e| format!("failed building pinned webhook client: {e}"))
}

/// Returns a cached redirect-disabled pinned client (bounded to `MAX_PINNED_CLIENTS`) to reuse TLS pools.
pub fn get_or_build_pinned_client(
    host: &str,
    pinned_addrs: &[SocketAddr],
) -> Result<reqwest::Client, String> {
    let mut sorted = pinned_addrs.to_vec();
    sorted.sort();
    let key = (normalize_webhook_host(host), sorted.clone());
    if let Ok(cache) = pinned_client_cache().lock() {
        if let Some(existing) = cache.get(&key) {
            return Ok(existing.clone());
        }
    }
    let client = build_pinned_client(&key.0, &sorted)?;
    if let Ok(mut cache) = pinned_client_cache().lock() {
        if cache.len() >= MAX_PINNED_CLIENTS {
            cache.clear();
        }
        cache.insert(key, client.clone());
    }
    Ok(client)
}

#[cfg(test)]
fn pinned_client_cache_len() -> usize {
    pinned_client_cache().lock().map_or(0, |c| c.len())
}

pub async fn run_webhook_loop(
    db: NodeDb,
    secrets: Arc<FileSecretProvider>,
    mut shutdown: watch::Receiver<bool>,
) {
    let poll_secs: u64 = std::env::var("WEBHOOK_POLL_SECS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(5)
        .clamp(2, 120);

    info!(
        poll_secs,
        "outbound HMAC webhook worker started (DNS-pinned, redirects disabled)"
    );
    let mut ticker = tokio::time::interval(Duration::from_secs(poll_secs));

    loop {
        tokio::select! {
            _ = ticker.tick() => {
                if let Err(e) = dispatch_due_batch(&db, &secrets).await {
                    warn!(error = %e, "webhook dispatch error");
                }
            }
            _ = shutdown.changed() => {
                if *shutdown.borrow() {
                    info!("outbound HMAC webhook worker stopped");
                    break;
                }
            }
        }
    }
}

async fn dispatch_due_batch(db: &NodeDb, secrets: &FileSecretProvider) -> Result<(), sqlx::Error> {
    let jobs = db.claim_due_webhooks(10).await?;
    for job in jobs {
        // Every result write is guarded by this job's lease token in the DB;
        // if the lease expired and another worker reclaimed the row, our
        // write affects zero rows and cannot overwrite their outcome.
        let Some(url_str) = job.webhook_url.as_deref().filter(|u| !u.trim().is_empty()) else {
            // Retryable: the merchant may set a URL via the API before the
            // next attempt; dead-letters after MAX_WEBHOOK_ATTEMPTS.
            record_webhook_result(
                db,
                job.id,
                job.lease_token,
                job.attempts,
                None,
                false,
                Some("missing webhook_url"),
            )
            .await;
            continue;
        };
        let allow_http = allow_insecure_http_webhooks();
        if !is_safe_webhook_url_with_policy(url_str, allow_http) {
            record_webhook_result(
                db,
                job.id,
                job.lease_token,
                job.attempts,
                None,
                true,
                Some("blocked unsafe webhook URL (SSRF/HTTPS policy)"),
            )
            .await;
            continue;
        }
        let (parsed_url, pinned_addrs) = match resolve_and_pin_webhook_url(url_str).await {
            Ok(resolved) => resolved,
            Err(error) => {
                let retryable = is_retryable_dns_failure(&error);
                record_webhook_result(
                    db,
                    job.id,
                    job.lease_token,
                    job.attempts,
                    None,
                    !retryable,
                    Some(if retryable {
                        "temporary DNS resolution failure"
                    } else {
                        "blocked unsafe DNS resolution (SSRF/rebinding guard)"
                    }),
                )
                .await;
                continue;
            }
        };
        let Some(host) = parsed_url.host_str() else {
            record_webhook_result(
                db,
                job.id,
                job.lease_token,
                job.attempts,
                None,
                true,
                Some("missing webhook host"),
            )
            .await;
            continue;
        };
        let Ok(pinned_http) = get_or_build_pinned_client(host, &pinned_addrs) else {
            record_webhook_result(
                db,
                job.id,
                job.lease_token,
                job.attempts,
                None,
                false,
                Some("failed to pin webhook client"),
            )
            .await;
            continue;
        };
        // Resolve the webhook secret from the provider by reference;
        // fail closed (no unsigned delivery) if it is unavailable.
        let plain_secret = match job
            .webhook_secret_ref
            .as_deref()
            .ok_or_else(|| "webhook secret reference missing (fail-closed)".to_string())
            .and_then(SecretRef::parse)
            .and_then(|reference| secrets.get(&reference))
        {
            Ok(secret) => secret,
            Err(e) => {
                record_webhook_result(
                    db,
                    job.id,
                    job.lease_token,
                    job.attempts,
                    None,
                    false,
                    Some(&e),
                )
                .await;
                continue;
            }
        };
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let body = build_delivery_body(job.id, &job.event_type, &job.payload);
        let sig = sign_delivery_signature(plain_secret.expose_secret().as_bytes(), ts, &body);

        match pinned_http
            .post(parsed_url)
            .header("Content-Type", "application/json")
            .header("X-SweepRoute-Signature", sig)
            .header("X-SweepRoute-Event", &job.event_type)
            .header("X-SweepRoute-Event-Id", job.id.to_string())
            .header("X-SweepRoute-Delivery-Id", job.id.to_string())
            .body(body)
            .send()
            .await
        {
            Ok(resp) => {
                let code = i32::from(resp.status().as_u16());
                // Redirect responses are NEVER followed and are treated as failed deliveries.
                let err_msg = if resp.status().is_success() {
                    None
                } else {
                    Some(format!("HTTP {code}"))
                };
                record_webhook_result(
                    db,
                    job.id,
                    job.lease_token,
                    job.attempts,
                    Some(code),
                    false,
                    err_msg.as_deref(),
                )
                .await;
            }
            Err(e) => {
                record_webhook_result(
                    db,
                    job.id,
                    job.lease_token,
                    job.attempts,
                    None,
                    false,
                    Some(&e.to_string()),
                )
                .await;
            }
        }
    }
    Ok(())
}

fn sign_delivery_signature(secret: &[u8], timestamp: u64, body: &[u8]) -> String {
    sign_webhook(secret, timestamp, body)
}

fn is_retryable_dns_failure(error: &str) -> bool {
    error == "DNS resolution timed out" || error.starts_with("DNS resolution failed:")
}

async fn record_webhook_result(
    db: &NodeDb,
    id: uuid::Uuid,
    lease_token: uuid::Uuid,
    prior_attempts: i32,
    http_status: Option<i32>,
    permanent: bool,
    error_msg: Option<&str>,
) {
    if let Err(error) = db
        .mark_webhook_result(
            id,
            lease_token,
            prior_attempts,
            http_status,
            permanent,
            error_msg,
        )
        .await
    {
        warn!(delivery_id = %id, error = %error, "failed to persist webhook delivery result");
    }
}

/// Resolves DNS once, validates EVERY returned IP, and returns `(url, pinned_addrs)`
/// so dispatch connects only to the validated IP(s) without re-resolving DNS.
pub async fn resolve_and_pin_webhook_url(
    raw: &str,
) -> Result<(reqwest::Url, Vec<SocketAddr>), String> {
    let mut url =
        reqwest::Url::parse(raw.trim()).map_err(|e| format!("invalid webhook URL: {e}"))?;
    let host_owned = normalize_webhook_host(url.host_str().ok_or("webhook URL missing host")?);
    let host = host_owned.as_str();
    // Dispatch must use the canonical host so it matches the pin override.
    if host.trim_matches(['[', ']']).parse::<IpAddr>().is_err() {
        url.set_host(Some(host))
            .map_err(|_| "invalid webhook host".to_string())?;
    }
    let port = url.port_or_known_default().unwrap_or(443);
    if let Ok(ip) = host.trim_matches(['[', ']']).parse::<IpAddr>() {
        if !is_safe_ip(ip) {
            return Err(format!("blocked unsafe literal IP {ip}"));
        }
        return Ok((url, vec![SocketAddr::new(ip, port)]));
    }
    let addrs: Vec<SocketAddr> = tokio::time::timeout(
        Duration::from_secs(3),
        tokio::net::lookup_host((host, port)),
    )
    .await
    .map_err(|_| "DNS resolution timed out".to_string())?
    .map_err(|e| format!("DNS resolution failed: {e}"))?
    .collect();
    let ips: Vec<IpAddr> = addrs.iter().map(|a| a.ip()).collect();
    if !validate_resolved_ips(&ips) {
        return Err("DNS resolved to blocked/special/empty IP list".to_string());
    }
    Ok((url, addrs))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ssrf_guard_blocks_internal_and_metadata_urls() {
        assert!(!is_safe_webhook_url("http://127.0.0.1:8080/hook"));
        assert!(!is_safe_webhook_url("http://localhost/hook"));
        assert!(!is_safe_webhook_url(
            "http://169.254.169.254/latest/meta-data"
        ));
        assert!(!is_safe_webhook_url("http://10.0.0.1/internal"));
        assert!(!is_safe_webhook_url("http://192.168.1.5/admin"));
        assert!(!is_safe_webhook_url("http://[::1]/hook"));
        assert!(!is_safe_webhook_url("file:///etc/passwd"));
        assert!(is_safe_webhook_url(
            "https://merchant.example.com/webhooks/sweeproute"
        ));
    }

    #[test]
    fn test_webhook_dns_rebinding_refused() {
        let rebind_loopback: IpAddr = "127.0.0.1".parse().unwrap();
        let rebind_meta: IpAddr = "169.254.169.254".parse().unwrap();
        let rebind_priv: IpAddr = "10.0.0.5".parse().unwrap();
        let rebind_cgnat: IpAddr = "100.64.0.1".parse().unwrap();
        let rebind_v4_mapped: IpAddr = "::ffff:127.0.0.1".parse().unwrap();
        let rebind_v6_ll: IpAddr = "fe80::1".parse().unwrap();
        let rebind_doc_v4: IpAddr = "192.0.2.1".parse().unwrap();
        let rebind_doc_v6: IpAddr = "2001:db8::1".parse().unwrap();
        let rebind_bench: IpAddr = "198.18.0.1".parse().unwrap();
        let rebind_mcast: IpAddr = "224.0.0.1".parse().unwrap();
        let public_ip: IpAddr = "93.184.216.34".parse().unwrap();
        assert!(!validate_resolved_ips(&[public_ip, rebind_loopback]));
        assert!(!validate_resolved_ips(&[rebind_meta]));
        assert!(!validate_resolved_ips(&[rebind_priv]));
        assert!(!validate_resolved_ips(&[rebind_cgnat]));
        assert!(!validate_resolved_ips(&[rebind_v4_mapped]));
        assert!(!validate_resolved_ips(&[rebind_v6_ll]));
        assert!(!validate_resolved_ips(&[rebind_doc_v4]));
        assert!(!validate_resolved_ips(&[rebind_doc_v6]));
        assert!(!validate_resolved_ips(&[rebind_bench]));
        assert!(!validate_resolved_ips(&[rebind_mcast]));
        assert!(!validate_resolved_ips(&[]));
        assert!(validate_resolved_ips(&[public_ip]));
    }

    #[test]
    fn test_p0_7_ip_pinning_and_special_ranges() {
        // HTTPS required by default (plain http blocked unless explicit dev/testnet opt-in)
        assert!(!is_safe_webhook_url_with_policy(
            "http://merchant.example.com/hook",
            false
        ));
        assert!(is_safe_webhook_url_with_policy(
            "http://merchant.example.com/hook",
            true
        ));
        assert!(is_safe_webhook_url_with_policy(
            "https://merchant.example.com/hook",
            false
        ));
        // Credentials in URL rejected
        assert!(!is_safe_webhook_url_with_policy(
            "https://user:pass@merchant.example.com/hook",
            false
        ));
        // Special IP literals, transition prefixes, trailing-dot names, and shorthand/hex/octal IPv4 rejected even on https://
        for blocked in [
            "https://[::ffff:127.0.0.1]/hook",
            "https://[::ffff:10.0.0.1]/hook",
            "https://[::127.0.0.1]/hook",
            "https://[::10.0.0.1]/hook",
            "https://[64:ff9b::7f00:1]/hook",
            "https://[64:ff9b:1::1]/hook",
            "https://[2002:7f00:0001::1]/hook",
            "https://[2001:0000:4136:e378:8000:63bf:3fff:fdd2]/hook",
            "https://[100::1]/hook",
            "https://[fe80::1]/hook",
            "https://100.64.0.1/hook",
            "https://198.18.0.1/hook",
            "https://203.0.113.5/hook",
            "https://224.0.0.1/hook",
            "https://localhost./hook",
            "https://metadata.google.internal./hook",
            "https://127.1/hook",
            "https://0177.0.0.1/hook",
            "https://0x7f000001/hook",
            "https://2130706433/hook",
        ] {
            assert!(
                !is_safe_webhook_url_with_policy(blocked, false),
                "must block {blocked}"
            );
        }
        // Public IPv6-literal HTTPS URL MUST be accepted.
        let pub_v6_url = "https://[2606:2800:220:1:248:1893:25c8:1946]/hook";
        assert!(
            is_safe_webhook_url_with_policy(pub_v6_url, false),
            "must allow public IPv6 literal"
        );
        assert!(is_safe_ip(
            "2606:2800:220:1:248:1893:25c8:1946".parse().unwrap()
        ));
        assert!(!is_safe_webhook_url("http://merchant.example.com/hook"));

        // Live TCP E2E proof: cached pinned client hits the pinned socket address directly
        // without re-resolving DNS (`rebind.invalid`), reuses cache entry, and refuses 302 redirects.
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            let (_, v6_addrs) = resolve_and_pin_webhook_url(pub_v6_url).await.unwrap();
            assert_eq!(v6_addrs.len(), 1);
            assert_eq!(v6_addrs[0].port(), 443);

            let target = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let target_addr = target.local_addr().unwrap();
            let redirect_sink = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let sink_addr = redirect_sink.local_addr().unwrap();

            let hit_flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let hit_clone = hit_flag.clone();
            tokio::spawn(async move {
              for _ in 0..2 {
                if let Ok((mut sock, _)) = target.accept().await {
                    let mut buf = [0u8; 2048];
                    let n = sock.read(&mut buf).await.unwrap_or(0);
                    let raw = String::from_utf8_lossy(&buf[..n]).to_lowercase();
                    assert!(raw.contains("host: rebind.invalid"), "Host header must preserve hostname: {raw}");
                    let resp = format!(
                        "HTTP/1.1 302 Found\r\nLocation: http://{sink_addr}/stolen\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                    hit_clone.store(true, std::sync::atomic::Ordering::SeqCst);
                }
              }
            });

            let sink_hit = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let sink_clone = sink_hit.clone();
            tokio::spawn(async move {
                if let Ok((_sock, _)) = redirect_sink.accept().await {
                    sink_clone.store(true, std::sync::atomic::Ordering::SeqCst);
                }
            });

            let before_cache = pinned_client_cache_len();
            let client = get_or_build_pinned_client("rebind.invalid", &[target_addr]).unwrap();
            let after_first = pinned_client_cache_len();
            let cached = get_or_build_pinned_client("rebind.invalid.", &[target_addr]).unwrap();
            assert_eq!(pinned_client_cache_len(), after_first, "trailing-dot alias must hit same cache entry");
            assert!(after_first >= before_cache);

            let resp = client
                .post(format!("http://rebind.invalid:{}/hook", target_addr.port()))
                .body("{}")
                .send()
                .await
                .unwrap();
            assert_eq!(resp.status().as_u16(), 302);
            // Server sets hit_flag after write_all; poll briefly (race).
            for _ in 0..100 {
                if hit_flag.load(std::sync::atomic::Ordering::SeqCst) { break; }
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
            assert!(hit_flag.load(std::sync::atomic::Ordering::SeqCst));
            // Regression: the cached client must also pin the trailing-dot
            // URL form. Before the fix the cache key stripped the dot but
            // the DNS override did not, so this request re-resolved DNS
            // (rebind.invalid has no DNS) instead of hitting the pin.
            assert_eq!(normalize_webhook_host("Rebind.INVALID."), "rebind.invalid");
            let resp_dot = cached
                .post(format!("http://rebind.invalid.:{}/hook", target_addr.port()))
                .body("{}")
                .send()
                .await
                .unwrap();
            assert_eq!(resp_dot.status().as_u16(), 302);
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            assert!(!sink_hit.load(std::sync::atomic::Ordering::SeqCst), "302 redirect MUST NOT be followed");
        });
    }

    #[test]
    fn c_core_ssrf_stricter_than_pre_core_node_copy() {
        // Documented core fix (CORE-3 mismatch log): the pre-core node copy
        // allowed IPv4-mapped/compatible forms wrapping a public IPv4 and
        // lacked single-label/internal-TLD, IETF-special, 3fff and
        // 192.88.99 exclusions. Core blocks all of them, fail-closed.
        for blocked in [
            "https://[::ffff:93.184.216.34]/hook",
            "https://[::93.184.216.34]/hook",
            "https://metadata/hook",
            "https://host.corp/hook",
            "https://host.onion/hook",
            "https://bad_host.example.com/hook",
            "https://[2001:2::1]/hook",
            "https://[3fff::1]/hook",
            "https://[5f00::1]/hook",
            "https://192.88.99.1/hook",
        ] {
            assert!(
                !is_safe_webhook_url_with_policy(blocked, false),
                "must block {blocked}"
            );
        }
        assert!(!is_safe_ip("::ffff:93.184.216.34".parse().unwrap()));
        assert!(is_safe_webhook_url_with_policy(
            "https://merchant.example.com/hook",
            false
        ));
    }

    #[test]
    fn signature_header_is_deterministic_and_formatted() {
        let sig = sign_webhook(
            b"whsec_test",
            1_700_000_000,
            br#"{"event":"payment.complete"}"#,
        );
        // Golden HMAC-SHA256 vector: byte-identical to the pre-core node copy.
        assert_eq!(
            sig,
            "t=1700000000,v1=d2b4e5b262214cdd446377248e1f63eff03699cf5fd0b0a559c72af0b132ff80"
        );
    }

    #[test]
    fn test_transient_dns_failures_are_retried_but_ssrf_blocks_are_terminal() {
        assert!(is_retryable_dns_failure("DNS resolution timed out"));
        assert!(is_retryable_dns_failure(
            "DNS resolution failed: temporary failure"
        ));
        assert!(!is_retryable_dns_failure(
            "DNS resolved to blocked/special/empty IP list"
        ));
        assert!(!is_retryable_dns_failure(
            "blocked unsafe literal IP 127.0.0.1"
        ));
    }

    #[test]
    fn test_webhook_signature_verify_rejects_tamper_and_stale() {
        let body = br#"{"event":"payment.complete","paymentId":"p1"}"#;
        let sig = sign_webhook(b"whsec_test", 1_700_000_000, body);
        assert!(verify_webhook(
            b"whsec_test",
            &sig,
            body,
            1_700_000_100,
            300
        ));
        assert!(verify_webhook(
            b"whsec_test",
            &sig,
            body,
            1_700_000_000 + 300,
            300
        ));
        assert!(verify_webhook(
            b"whsec_test",
            &sig,
            body,
            1_700_000_000 - 300,
            300
        ));
        assert!(!verify_webhook(
            b"whsec_test",
            &sig,
            br#"{"event":"payment.complete","paymentId":"p2"}"#,
            1_700_000_100,
            300
        ));
        assert!(!verify_webhook(
            b"whsec_other",
            &sig,
            body,
            1_700_000_100,
            300
        ));
        assert!(!verify_webhook(
            b"whsec_test",
            &sig,
            body,
            1_700_000_000 + 301,
            300
        ));
        assert!(!verify_webhook(
            b"whsec_test",
            &sig,
            body,
            1_700_000_000 - 301,
            300
        ));
        assert!(!verify_webhook(
            b"whsec_test",
            "garbage",
            body,
            1_700_000_100,
            300
        ));
    }

    #[tokio::test]
    async fn c20_webhook_hmac_verification_behaves_over_http() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let receiver = tokio::spawn(async move {
            for _ in 0..2 {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut request = Vec::new();
                let mut buf = [0u8; 1024];
                let (header_end, content_length) = loop {
                    let n = socket.read(&mut buf).await.unwrap();
                    assert!(n > 0, "request ended before headers");
                    request.extend_from_slice(&buf[..n]);
                    if let Some(end) = request.windows(4).position(|w| w == b"\r\n\r\n") {
                        let headers = String::from_utf8_lossy(&request[..end]).to_ascii_lowercase();
                        let length = headers
                            .lines()
                            .find_map(|line| line.strip_prefix("content-length: "))
                            .and_then(|n| n.parse::<usize>().ok())
                            .expect("content length");
                        break (end + 4, length);
                    }
                };
                while request.len() < header_end + content_length {
                    let n = socket.read(&mut buf).await.unwrap();
                    assert!(n > 0, "request ended before body");
                    request.extend_from_slice(&buf[..n]);
                }
                let headers = String::from_utf8_lossy(&request[..header_end]).to_ascii_lowercase();
                let signature = headers
                    .lines()
                    .find_map(|line| line.strip_prefix("x-sweeproute-signature: "))
                    .expect("signature header");
                let timestamp = signature
                    .strip_prefix("t=")
                    .and_then(|value| value.split_once(",v1="))
                    .and_then(|(ts, _)| ts.parse::<u64>().ok())
                    .expect("signature timestamp");
                let body = &request[header_end..header_end + content_length];
                let status = if verify_webhook(b"whsec_http_test", signature, body, timestamp, 300)
                {
                    "200 OK"
                } else {
                    "401 Unauthorized"
                };
                socket
                    .write_all(
                        format!(
                            "HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                        )
                        .as_bytes(),
                    )
                    .await
                    .unwrap();
            }
        });
        let body = br#"{"event":"payment.complete","paymentId":"p1"}"#;
        let timestamp = 1_700_000_000;
        let signature = sign_delivery_signature(b"whsec_http_test", timestamp, body);
        let response = reqwest::Client::new()
            .post(format!("http://{addr}/hook"))
            .header("X-SweepRoute-Signature", signature)
            .body(body.to_vec())
            .send()
            .await
            .unwrap();
        assert_eq!(response.status().as_u16(), 200);
        let response = reqwest::Client::new()
            .post(format!("http://{addr}/hook"))
            .header(
                "X-SweepRoute-Signature",
                sign_delivery_signature(b"whsec_http_test", timestamp, body),
            )
            .body(br#"{"event":"payment.complete","paymentId":"p2"}"#.to_vec())
            .send()
            .await
            .unwrap();
        assert_eq!(response.status().as_u16(), 401);
        receiver.await.unwrap();
        assert!(
            include_str!("webhooks.rs").contains(
                "let sig = sign_delivery_signature(plain_secret.expose_secret().as_bytes(), ts, &body);"
            ),
            "webhook dispatch must use the tested core HMAC signer"
        );
    }

    #[test]
    fn test_webhook_envelope_event_id_is_stable() {
        let id = uuid::Uuid::new_v4();
        let payload = serde_json::json!({
            "event": "sweep.confirmed",
            "id": "payload-controlled-id",
            "eventId": "payload-controlled-event-id",
            "batchId": "b1"
        });
        let first = build_delivery_body(id, "sweep.confirmed", &payload);
        let retry = build_delivery_body(id, "sweep.confirmed", &payload);
        assert_eq!(
            first, retry,
            "retry of one logical event must send identical body/event id"
        );
        let parsed: serde_json::Value = serde_json::from_slice(&first).unwrap();
        assert_eq!(parsed["id"], id.to_string());
        assert_eq!(parsed["eventId"], id.to_string());
        assert_eq!(parsed["event"], "sweep.confirmed");
        assert_eq!(parsed["batchId"], "b1");
    }

    #[test]
    fn test_webhook_outcome_dead_letters_after_max_attempts() {
        assert_eq!(
            classify_delivery_outcome(0, Some(500), false),
            DeliveryOutcome::Retry
        );
        assert_eq!(
            classify_delivery_outcome(1, Some(200), false),
            DeliveryOutcome::Delivered
        );
        assert_eq!(
            classify_delivery_outcome(0, None, false),
            DeliveryOutcome::Retry
        );
        assert_eq!(
            classify_delivery_outcome(MAX_WEBHOOK_ATTEMPTS - 1, Some(500), false),
            DeliveryOutcome::DeadLetter
        );
        assert_eq!(
            classify_delivery_outcome(0, Some(400), true),
            DeliveryOutcome::DeadLetter
        );
        assert_eq!(
            [1, 2, 3, 4, 5].map(next_retry_delay_secs),
            [30, 120, 600, 3600, 21600]
        );
    }
}
