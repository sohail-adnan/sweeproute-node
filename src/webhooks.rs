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
use subtle::ConstantTimeEq;

use crate::{
    auth::sign_hmac_sha256_hex,
    db::NodeDb,
    secrets::{FileSecretProvider, SecretRef},
};

pub const MAX_WEBHOOK_ATTEMPTS: i32 = 6;
const MAX_PINNED_CLIENTS: usize = 64;

type PinnedClientKey = (String, Vec<SocketAddr>);

fn pinned_client_cache() -> &'static Mutex<HashMap<PinnedClientKey, reqwest::Client>> {
    static CACHE: OnceLock<Mutex<HashMap<PinnedClientKey, reqwest::Client>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn next_retry_delay_secs(attempts: i32) -> i64 {
    match attempts {
        1 => 30,
        2 => 120,
        3 => 600,
        4 => 3600,
        _ => 21600,
    }
}

pub fn build_signature_header(secret: &str, timestamp: u64, body: &[u8]) -> String {
    let mut signed = Vec::with_capacity(32 + body.len());
    signed.extend_from_slice(timestamp.to_string().as_bytes());
    signed.push(b'.');
    signed.extend_from_slice(body);
    let mac = sign_hmac_sha256_hex(secret.as_bytes(), &signed);
    format!("t={timestamp},v1={mac}")
}

/// Default receiver tolerance for signature timestamps, in seconds.
pub const SIGNATURE_TOLERANCE_SECS: u64 = 300;

/// Verifies an `X-SweepRoute-Signature` header (`t=<unix>,v1=<hmac hex>`)
/// against the raw body. Rejects tampered bodies, wrong secrets, malformed
/// headers, and timestamps outside `tolerance_secs` of `now_secs` (replay).
pub fn verify_signature_header(secret: &str, header: &str, body: &[u8], now_secs: u64, tolerance_secs: u64) -> bool {
    let mut timestamp: Option<u64> = None;
    let mut signature: Option<&str> = None;
    for part in header.split(',') {
        let Some((k, v)) = part.trim().split_once('=') else { return false };
        match k {
            "t" => timestamp = v.parse().ok(),
            "v1" => signature = Some(v),
            _ => {}
        }
    }
    let (Some(ts), Some(sig)) = (timestamp, signature) else { return false };
    if ts.abs_diff(now_secs) > tolerance_secs {
        return false;
    }
    let expected = build_signature_header(secret, ts, body);
    let Some(expected_sig) = expected.split(",v1=").nth(1) else { return false };
    bool::from(expected_sig.as_bytes().ct_eq(sig.as_bytes()))
}

/// Builds the exact signed body for a delivery. The stable event id (the
/// delivery row id) is embedded as `id`/`eventId` so every retry of one
/// logical event is byte-identical and receivers can dedupe on it.
pub fn build_delivery_body(event_id: uuid::Uuid, event_type: &str, payload: &serde_json::Value) -> Vec<u8> {
    let mut body = match payload {
        serde_json::Value::Object(map) => map.clone(),
        _ => serde_json::Map::new(),
    };
    body.insert("id".to_string(), serde_json::json!(event_id.to_string()));
    body.insert("eventId".to_string(), serde_json::json!(event_id.to_string()));
    body.entry("event".to_string())
        .or_insert_with(|| serde_json::json!(event_type));
    serde_json::to_vec(&serde_json::Value::Object(body)).unwrap_or_default()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeliveryOutcome {
    Delivered,
    Retry,
    DeadLetter,
}

/// Decides the fate of one attempt. `prior_attempts` is the attempt count
/// before this attempt. Non-2xx/network failures retry with backoff until
/// `MAX_WEBHOOK_ATTEMPTS` total attempts, then dead-letter; a permanent
/// failure (unsafe URL, undecryptable secret) dead-letters immediately.
pub fn classify_delivery_outcome(prior_attempts: i32, http_status: Option<i32>, permanent: bool) -> DeliveryOutcome {
    if matches!(http_status, Some(code) if (200..300).contains(&code)) && !permanent {
        return DeliveryOutcome::Delivered;
    }
    if permanent || prior_attempts + 1 >= MAX_WEBHOOK_ATTEMPTS {
        return DeliveryOutcome::DeadLetter;
    }
    DeliveryOutcome::Retry
}

fn allow_insecure_http_webhooks() -> bool {
    std::env::var("ALLOW_INSECURE_HTTP_WEBHOOKS")
        .map(|v| v == "true")
        .unwrap_or(false)
}

/// Validates a webhook URL against SSRF, credentials-in-URL, and cleartext HTTP (unless explicitly opted in).
pub fn is_safe_webhook_url(raw: &str) -> bool {
    is_safe_webhook_url_with_policy(raw, allow_insecure_http_webhooks())
}

pub fn is_safe_webhook_url_with_policy(raw: &str, allow_http: bool) -> bool {
    let Ok(url) = reqwest::Url::parse(raw.trim()) else {
        return false;
    };
    match url.scheme() {
        "https" => {}
        "http" if allow_http => {}
        _ => return false,
    }
    if !url.username().is_empty() || url.password().is_some() {
        return false;
    }
    let Some(host) = url.host_str() else {
        return false;
    };
    let lower = host.trim_end_matches('.').to_lowercase();
    if lower.is_empty()
        || lower == "localhost"
        || lower.ends_with(".localhost")
        || lower.ends_with(".local")
        || lower.ends_with(".internal")
        || lower == "metadata.google.internal"
    {
        return false;
    }
    if let Ok(ip) = lower.trim_matches(['[', ']']).parse::<IpAddr>() {
        return is_safe_ip(ip);
    }
    true
}

/// Canonical webhook hostname: lower-case, no trailing root dot. The URL
/// host, the DNS lookup, the pinned-client override and the cache key must
/// all use this one form; otherwise a cached client built for
/// `example.com` is reused for `example.com.` (same cache key) while its
/// DNS override is registered under the other spelling, so reqwest misses
/// the override and re-resolves DNS unpinned (rebinding window).
pub fn normalize_webhook_host(host: &str) -> String {
    host.trim_end_matches('.').to_lowercase()
}

/// Builds a redirect-disabled HTTP client pinned exclusively to `pinned_addrs` for `host`,
/// eliminating validate-then-re-resolve DNS-rebinding TOCTOU while preserving TLS SNI verification.
pub fn build_pinned_client(host: &str, pinned_addrs: &[SocketAddr]) -> Result<reqwest::Client, String> {
    let mut builder = reqwest::Client::builder()
        .timeout(Duration::from_secs(8))
        // An env-configured proxy would resolve/connect itself and defeat
        // the IP pin entirely; webhook dispatch must connect directly.
        .no_proxy()
        .redirect(Policy::none());
    // Literal IP URLs bypass DNS already; only pin hostname resolutions.
    // Register both spellings so a cached client pins either URL form.
    let normalized = normalize_webhook_host(host);
    if normalized.trim_matches(['[', ']']).parse::<IpAddr>().is_err() {
        builder = builder
            .resolve_to_addrs(&normalized, pinned_addrs)
            .resolve_to_addrs(&format!("{normalized}."), pinned_addrs);
    }
    builder
        .build()
        .map_err(|e| format!("failed building pinned webhook client: {e}"))
}

/// Returns a cached redirect-disabled pinned client (bounded to `MAX_PINNED_CLIENTS`) to reuse TLS pools.
pub fn get_or_build_pinned_client(host: &str, pinned_addrs: &[SocketAddr]) -> Result<reqwest::Client, String> {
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
    pinned_client_cache().lock().map(|c| c.len()).unwrap_or(0)
}

pub async fn run_webhook_loop(db: NodeDb, secrets: Arc<FileSecretProvider>, mut shutdown: watch::Receiver<bool>) {
    let poll_secs: u64 = std::env::var("WEBHOOK_POLL_SECS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(5)
        .clamp(2, 120);

    info!(poll_secs, "outbound HMAC webhook worker started (DNS-pinned, redirects disabled)");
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
            let _ = db
                .mark_webhook_result(job.id, job.lease_token, job.attempts, None, false, Some("missing webhook_url"))
                .await;
            continue;
        };
        let allow_http = allow_insecure_http_webhooks();
        if !is_safe_webhook_url_with_policy(url_str, allow_http) {
            let _ = db
                .mark_webhook_result(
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
        let Ok((parsed_url, pinned_addrs)) = resolve_and_pin_webhook_url(url_str).await else {
            let _ = db
                .mark_webhook_result(
                    job.id,
                    job.lease_token,
                    job.attempts,
                    None,
                    true,
                    Some("blocked unsafe DNS resolution (SSRF/rebinding guard)"),
                )
                .await;
            continue;
        };
        let Some(host) = parsed_url.host_str() else {
            let _ = db
                .mark_webhook_result(job.id, job.lease_token, job.attempts, None, true, Some("missing webhook host"))
                .await;
            continue;
        };
        let Ok(pinned_http) = get_or_build_pinned_client(host, &pinned_addrs) else {
            let _ = db
                .mark_webhook_result(job.id, job.lease_token, job.attempts, None, false, Some("failed to pin webhook client"))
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
                let _ = db
                    .mark_webhook_result(job.id, job.lease_token, job.attempts, None, true, Some(&e))
                    .await;
                continue;
            }
        };
        let ts = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
        let body = build_delivery_body(job.id, &job.event_type, &job.payload);
        let sig = build_signature_header(plain_secret.expose_secret(), ts, &body);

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
                let code = resp.status().as_u16() as i32;
                // Redirect responses are NEVER followed and are treated as failed deliveries.
                let err_msg = if resp.status().is_success() { None } else { Some(format!("HTTP {code}")) };
                let _ = db
                    .mark_webhook_result(job.id, job.lease_token, job.attempts, Some(code), false, err_msg.as_deref())
                    .await;
            }
            Err(e) => {
                let _ = db
                    .mark_webhook_result(job.id, job.lease_token, job.attempts, None, false, Some(&e.to_string()))
                    .await;
            }
        }
    }
    Ok(())
}

/// Blocks loopback, RFC1918 private, link-local/metadata, CGNAT (100.64.0.0/10),
/// IPv4-mapped IPv6 (`::ffff:*`), IPv6 link-local (`fe80::/10`), unique-local (`fc00::/7`),
/// multicast, documentation, benchmarking, and reserved ranges.
pub fn is_safe_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let o = v4.octets();
            let is_this_net = o[0] == 0;
            let is_cgnat = o[0] == 100 && (64..=127).contains(&o[1]);
            let is_ietf_proto = o[0] == 192 && o[1] == 0 && o[2] == 0;
            let is_doc_v4 = (o[0] == 192 && o[1] == 0 && o[2] == 2)
                || (o[0] == 198 && o[1] == 51 && o[2] == 100)
                || (o[0] == 203 && o[1] == 0 && o[2] == 113);
            let is_benchmark = o[0] == 198 && (o[1] == 18 || o[1] == 19);
            let is_reserved = o[0] >= 240;

            !v4.is_loopback()
                && !v4.is_private()
                && !v4.is_link_local()
                && !v4.is_unspecified()
                && !v4.is_broadcast()
                && !v4.is_multicast()
                && !is_this_net
                && !is_cgnat
                && !is_ietf_proto
                && !is_doc_v4
                && !is_benchmark
                && !is_reserved
        }
        IpAddr::V6(v6) => {
            if let Some(mapped_v4) = v6.to_ipv4_mapped() {
                return is_safe_ip(IpAddr::V4(mapped_v4));
            }
            let s = v6.segments();
            // Deprecated IPv4-compatible IPv6 (::a.b.c.d, excluding :: and ::1 handled below).
            let is_v4_compat = s[0] == 0 && s[1] == 0 && s[2] == 0 && s[3] == 0 && s[4] == 0 && s[5] == 0
                && !v6.is_unspecified()
                && !v6.is_loopback();
            // NAT64 well-known (64:ff9b::/96) and local-use (64:ff9b:1::/48)
            let is_nat64_wk = s[0] == 0x0064 && s[1] == 0xff9b && s[2] == 0 && s[3] == 0 && s[4] == 0 && s[5] == 0;
            let is_nat64_local = s[0] == 0x0064 && s[1] == 0xff9b && s[2] == 0x0001;
            // 6to4 (2002::/16), Teredo (2001:0000::/32), Discard-Only (100::/64)
            let is_6to4 = s[0] == 0x2002;
            let is_teredo = s[0] == 0x2001 && s[1] == 0x0000;
            let is_discard = s[0] == 0x0100 && s[1] == 0 && s[2] == 0 && s[3] == 0;
            let is_ula = (s[0] & 0xfe00) == 0xfc00;
            let is_link_local = (s[0] & 0xffc0) == 0xfe80;
            let is_site_local = (s[0] & 0xffc0) == 0xfec0;
            let is_doc_v6 = s[0] == 0x2001 && s[1] == 0x0db8;
            !v6.is_loopback()
                && !v6.is_unspecified()
                && !v6.is_multicast()
                && !is_v4_compat
                && !is_nat64_wk
                && !is_nat64_local
                && !is_6to4
                && !is_teredo
                && !is_discard
                && !is_ula
                && !is_link_local
                && !is_site_local
                && !is_doc_v6
        }
    }
}

pub fn validate_resolved_ips(ips: &[IpAddr]) -> bool {
    !ips.is_empty() && ips.iter().all(|&ip| is_safe_ip(ip))
}

/// Resolves DNS once, validates EVERY returned IP, and returns `(url, pinned_addrs)`
/// so dispatch connects only to the validated IP(s) without re-resolving DNS.
pub async fn resolve_and_pin_webhook_url(raw: &str) -> Result<(reqwest::Url, Vec<SocketAddr>), String> {
    let mut url = reqwest::Url::parse(raw.trim()).map_err(|e| format!("invalid webhook URL: {e}"))?;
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

#[allow(dead_code)]
pub async fn resolve_and_validate_webhook_url(raw: &str) -> bool {
    resolve_and_pin_webhook_url(raw).await.is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ssrf_guard_blocks_internal_and_metadata_urls() {
        assert!(!is_safe_webhook_url("http://127.0.0.1:8080/hook"));
        assert!(!is_safe_webhook_url("http://localhost/hook"));
        assert!(!is_safe_webhook_url("http://169.254.169.254/latest/meta-data"));
        assert!(!is_safe_webhook_url("http://10.0.0.1/internal"));
        assert!(!is_safe_webhook_url("http://192.168.1.5/admin"));
        assert!(!is_safe_webhook_url("http://[::1]/hook"));
        assert!(!is_safe_webhook_url("file:///etc/passwd"));
        assert!(is_safe_webhook_url("https://merchant.example.com/webhooks/sweeproute"));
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
        assert!(!is_safe_webhook_url_with_policy("http://merchant.example.com/hook", false));
        assert!(is_safe_webhook_url_with_policy("http://merchant.example.com/hook", true));
        assert!(is_safe_webhook_url_with_policy("https://merchant.example.com/hook", false));
        // Credentials in URL rejected
        assert!(!is_safe_webhook_url_with_policy("https://user:pass@merchant.example.com/hook", false));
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
            assert!(!is_safe_webhook_url_with_policy(blocked, false), "must block {blocked}");
        }
        // Public IPv6-literal HTTPS URL MUST be accepted.
        let pub_v6_url = "https://[2606:2800:220:1:248:1893:25c8:1946]/hook";
        assert!(is_safe_webhook_url_with_policy(pub_v6_url, false), "must allow public IPv6 literal");
        assert!(is_safe_ip("2606:2800:220:1:248:1893:25c8:1946".parse().unwrap()));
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
    fn signature_header_is_deterministic_and_formatted() {
        let sig = build_signature_header("whsec_test", 1_700_000_000, br#"{"event":"payment.complete"}"#);
        assert!(sig.starts_with("t=1700000000,v1="));
    }

    #[test]
    fn test_webhook_signature_verify_rejects_tamper_and_stale() {
        let body = br#"{"event":"payment.complete","paymentId":"p1"}"#;
        let sig = build_signature_header("whsec_test", 1_700_000_000, body);
        assert!(verify_signature_header("whsec_test", &sig, body, 1_700_000_100, 300));
        assert!(!verify_signature_header("whsec_test", &sig, br#"{"event":"payment.complete","paymentId":"p2"}"#, 1_700_000_100, 300));
        assert!(!verify_signature_header("whsec_other", &sig, body, 1_700_000_100, 300));
        assert!(!verify_signature_header("whsec_test", &sig, body, 1_700_000_000 + 301, 300));
        assert!(!verify_signature_header("whsec_test", &sig, body, 1_700_000_000 - 301, 300));
        assert!(!verify_signature_header("whsec_test", "garbage", body, 1_700_000_100, 300));
    }

    #[test]
    fn test_webhook_envelope_event_id_is_stable() {
        let id = uuid::Uuid::new_v4();
        let payload = serde_json::json!({ "event": "sweep.confirmed", "batchId": "b1" });
        let first = build_delivery_body(id, "sweep.confirmed", &payload);
        let retry = build_delivery_body(id, "sweep.confirmed", &payload);
        assert_eq!(first, retry, "retry of one logical event must send identical body/event id");
        let parsed: serde_json::Value = serde_json::from_slice(&first).unwrap();
        assert_eq!(parsed["id"], id.to_string());
        assert_eq!(parsed["eventId"], id.to_string());
        assert_eq!(parsed["event"], "sweep.confirmed");
        assert_eq!(parsed["batchId"], "b1");
    }

    #[test]
    fn test_webhook_outcome_dead_letters_after_max_attempts() {
        assert_eq!(classify_delivery_outcome(0, Some(500), false), DeliveryOutcome::Retry);
        assert_eq!(classify_delivery_outcome(1, Some(200), false), DeliveryOutcome::Delivered);
        assert_eq!(classify_delivery_outcome(0, None, false), DeliveryOutcome::Retry);
        assert_eq!(
            classify_delivery_outcome(MAX_WEBHOOK_ATTEMPTS - 1, Some(500), false),
            DeliveryOutcome::DeadLetter
        );
        assert_eq!(classify_delivery_outcome(0, Some(400), true), DeliveryOutcome::DeadLetter);
        assert!(next_retry_delay_secs(1) < next_retry_delay_secs(2));
    }
}
