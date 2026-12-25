//! Outbound HMAC-SHA256 signed webhook worker with SSRF protection, disabled redirects,
//! and exponential backoff retries.

use std::{
    net::IpAddr,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use reqwest::redirect::Policy;
use tokio::sync::watch;
use tracing::{info, warn};

use crate::{auth::sign_hmac_sha256_hex, db::NodeDb};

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

pub async fn run_webhook_loop(db: NodeDb, mut shutdown: watch::Receiver<bool>) {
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
                if let Err(e) = dispatch_due_batch(&db, &http).await {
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

async fn dispatch_due_batch(db: &NodeDb, http: &reqwest::Client) -> Result<(), sqlx::Error> {
    let jobs = db.claim_due_webhooks(10).await?;
    for job in jobs {
        let Some(url) = job.webhook_url.as_deref().filter(|u| !u.trim().is_empty()) else {
            let _ = db
                .mark_webhook_result(job.id, job.attempts + 1, false, None, Some("missing webhook_url"))
                .await;
            continue;
        };
        if !is_safe_webhook_url(url) {
            let _ = db
                .mark_webhook_result(job.id, MAX_WEBHOOK_ATTEMPTS, false, None, Some("blocked unsafe webhook URL (SSRF guard)"))
                .await;
            continue;
        }
        let ts = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
        let body = serde_json::to_vec(&job.payload).unwrap_or_default();
        let sig = build_signature_header(&job.webhook_secret, ts, &body);

        match http
            .post(url)
            .header("Content-Type", "application/json")
            .header("X-SweepRoute-Signature", sig)
            .header("X-SweepRoute-Event", &job.event_type)
            .header("X-SweepRoute-Delivery-Id", job.id.to_string())
            .body(body)
            .send()
            .await
        {
            Ok(resp) => {
                let code = resp.status().as_u16() as i32;
                let ok = resp.status().is_success();
                let err_msg = if ok { None } else { Some(format!("HTTP {code}")) };
                let _ = db
                    .mark_webhook_result(job.id, job.attempts + 1, ok, Some(code), err_msg.as_deref())
                    .await;
            }
            Err(e) => {
                let _ = db
                    .mark_webhook_result(job.id, job.attempts + 1, false, None, Some(&e.to_string()))
                    .await;
            }
        }
    }
    Ok(())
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
    fn signature_header_is_deterministic_and_formatted() {
        let sig = build_signature_header("whsec_test", 1_700_000_000, br#"{"event":"payment.complete"}"#);
        assert!(sig.starts_with("t=1700000000,v1="));
    }
}
