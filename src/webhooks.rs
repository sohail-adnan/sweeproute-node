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
    secrets::{FileSecretProvider, SecretProvider, SecretRef},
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
    // Header X-SweepRoute-Event and signed body event must agree:
    // payload data never overrides the delivery event type.
    body.insert("event".to_string(), serde_json::json!(event_type));
    serde_json::to_vec(&serde_json::Value::Object(body)).unwrap_or_default()
}

fn allow_insecure_http_webhooks() -> bool {
    crate::env_bool_true("ALLOW_INSECURE_HTTP_WEBHOOKS")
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
    let poll_secs: u64 = crate::env_number_or("WEBHOOK_POLL_SECS", 5).clamp(2, 120);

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
            .and_then(|reference| {
                let fingerprint = job.webhook_secret_fingerprint.as_deref().ok_or_else(|| {
                    format!(
                        "secret {} fingerprint missing (fail-closed)",
                        reference.as_str()
                    )
                })?;
                secrets.get_verified(&reference, fingerprint)
            }) {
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
mod tests;
