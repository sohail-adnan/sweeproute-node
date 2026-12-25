//! Outbound HMAC-SHA256 signed webhook worker with SSRF protection, disabled redirects,
//! and exponential backoff retries.

use std::{
    net::IpAddr,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use reqwest::redirect::Policy;
use tokio::sync::watch;
use tracing::{info, warn};

use std::sync::Arc;

use secrecy::ExposeSecret;

use crate::{
    auth::{constant_time_eq, sign_hmac_sha256_hex},
    db::NodeDb,
    secrets::{FileSecretProvider, SecretRef},
};

pub const MAX_WEBHOOK_ATTEMPTS: i32 = 6;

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
    constant_time_eq(expected_sig.as_bytes(), sig.as_bytes())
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

/// Validates a webhook URL to block SSRF against localhost, metadata IPs, and private RFC1918 networks.
pub fn is_safe_webhook_url(raw: &str) -> bool {
    let Ok(url) = reqwest::Url::parse(raw.trim()) else {
        return false;
    };
    if !matches!(url.scheme(), "https" | "http") {
        return false;
    }
    let Some(host) = url.host_str() else {
        return false;
    };
    let lower = host.to_lowercase();
    if lower == "localhost"
        || lower.ends_with(".local")
        || lower.ends_with(".internal")
        || lower == "metadata.google.internal"
    {
        return false;
    }
    if let Ok(ip) = lower.trim_matches(['[', ']']).parse::<IpAddr>() {
        return match ip {
            IpAddr::V4(v4) => {
                !v4.is_loopback()
                    && !v4.is_private()
                    && !v4.is_link_local() // blocks 169.254.169.254 cloud metadata!
                    && !v4.is_unspecified()
                    && !v4.is_broadcast()
            }
            IpAddr::V6(v6) => {
                !v6.is_loopback() && !v6.is_unspecified() && (v6.segments()[0] & 0xfe00) != 0xfc00
            }
        };
    }
    true
}

pub async fn run_webhook_loop(db: NodeDb, secrets: Arc<FileSecretProvider>, mut shutdown: watch::Receiver<bool>) {
    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(8))
        .redirect(Policy::none()) // prevent redirect-based SSRF bypass
        .pool_max_idle_per_host(8)
        .build()
        .expect("webhook http client");

    let poll_secs: u64 = std::env::var("WEBHOOK_POLL_SECS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(5)
        .clamp(2, 120);

    info!(poll_secs, "outbound HMAC webhook worker started");
    let mut ticker = tokio::time::interval(Duration::from_secs(poll_secs));

    loop {
        tokio::select! {
            _ = ticker.tick() => {
                if let Err(e) = dispatch_due_batch(&db, &http, &secrets).await {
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

async fn dispatch_due_batch(db: &NodeDb, http: &reqwest::Client, secrets: &FileSecretProvider) -> Result<(), sqlx::Error> {
    let jobs = db.claim_due_webhooks(10).await?;
    for job in jobs {
        // Every result write is guarded by this job's lease token in the DB;
        // if the lease expired and another worker reclaimed the row, our
        // write affects zero rows and cannot overwrite their outcome.
        let Some(url) = job.webhook_url.as_deref().filter(|u| !u.trim().is_empty()) else {
            // Retryable: the merchant may set a URL via the API before the
            // next attempt; dead-letters after MAX_WEBHOOK_ATTEMPTS.
            let _ = db
                .mark_webhook_result(job.id, job.lease_token, job.attempts, None, false, Some("missing webhook_url"))
                .await;
            continue;
        };
        if !is_safe_webhook_url(url) || !resolve_and_validate_webhook_url(url).await {
            let _ = db
                .mark_webhook_result(job.id, job.lease_token, job.attempts, None, true, Some("blocked unsafe webhook URL or private DNS resolution (SSRF/rebinding guard)"))
                .await;
            continue;
        }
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

        match http
            .post(url)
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

pub fn is_safe_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            !v4.is_loopback()
                && !v4.is_private()
                && !v4.is_link_local()
                && !v4.is_unspecified()
                && !v4.is_broadcast()
        }
        IpAddr::V6(v6) => {
            !v6.is_loopback() && !v6.is_unspecified() && (v6.segments()[0] & 0xfe00) != 0xfc00
        }
    }
}

pub fn validate_resolved_ips(ips: &[IpAddr]) -> bool {
    !ips.is_empty() && ips.iter().all(|&ip| is_safe_ip(ip))
}

/// Resolves DNS at dispatch time and refuses any private/loopback/link-local/metadata IP (anti-DNS-rebinding).
pub async fn resolve_and_validate_webhook_url(raw: &str) -> bool {
    let Ok(url) = reqwest::Url::parse(raw.trim()) else {
        return false;
    };
    let Some(host) = url.host_str() else {
        return false;
    };
    let port = url.port_or_known_default().unwrap_or(443);
    if let Ok(ip) = host.trim_matches(['[', ']']).parse::<IpAddr>() {
        return is_safe_ip(ip);
    }
    let Ok(Ok(addrs)) = tokio::time::timeout(Duration::from_secs(3), tokio::net::lookup_host((host, port))).await else {
        return false;
    };
    let ips: Vec<IpAddr> = addrs.map(|a| a.ip()).collect();
    validate_resolved_ips(&ips)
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
        let public_ip: IpAddr = "93.184.216.34".parse().unwrap();
        assert!(!validate_resolved_ips(&[public_ip, rebind_loopback]));
        assert!(!validate_resolved_ips(&[rebind_meta]));
        assert!(!validate_resolved_ips(&[rebind_priv]));
        assert!(!validate_resolved_ips(&[]));
        assert!(validate_resolved_ips(&[public_ip]));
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
