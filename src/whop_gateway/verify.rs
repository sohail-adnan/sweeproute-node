//! Whop webhook signature verification (Standard Webhooks,
//! with Whop's one deviation).
//!
//! Whop signs the string `{webhook-id}.{webhook-timestamp}.
//! {raw body}` with HMAC-SHA256. The key is the UTF-8 bytes of
//! the whole `ws_…` secret, prefix included — it is NOT
//! stripped and NOT base64-decoded (generic Standard Webhooks
//! libraries expect a `whsec_` secret and base64-decode their
//! key; passing a Whop secret to one unchanged fails every
//! check, which is why this verifier is written against
//! Whop's published rule directly). The `webhook-signature`
//! header carries `v1,<base64>` entries, space-separated when
//! several exist. A request whose timestamp is more than five
//! minutes from the receiver's clock is rejected (replay
//! protection, per Whop's documentation).
//!
//! Library-first: the MAC is the `hmac` crate's, and the
//! comparison is its constant-time `verify_slice` over the
//! base64-decoded candidate — no hand-rolled comparison and
//! no hand-rolled crypto. Hand-rolled remainder: the signed
//! string assembly and the header parsing, which are Whop's
//! wire protocol itself.
//!
//! This function is pure: the caller supplies the current
//! time, so the documented Whop test vector (whose timestamp
//! is in the past) can be exercised with the tolerance check
//! pointed at the vector's own instant.

use base64::Engine as _;
use hmac::{Hmac, Mac};
use sha2::Sha256;

type HmacSha256 = Hmac<Sha256>;

/// Whop's published replay tolerance, in seconds.
pub const TIMESTAMP_TOLERANCE_SECS: i64 = 300;

/// Verify one delivery. Returns `true` only when a `v1`
/// signature in the header matches the HMAC of the signed
/// string under `secret` AND the timestamp is inside the
/// tolerance around `now_unix`. Every failure — missing or
/// unparseable headers, stale timestamp, no matching
/// signature — is the same `false`; the caller answers 401
/// and applies nothing.
#[must_use]
pub fn verify_whop_webhook(
    secret: &str,
    webhook_id: &str,
    webhook_timestamp: &str,
    webhook_signature: &str,
    raw_body: &[u8],
    now_unix: i64,
) -> bool {
    if webhook_id.is_empty() || secret.is_empty() {
        return false;
    }
    let Ok(timestamp) = webhook_timestamp.parse::<i64>() else {
        return false;
    };
    if (now_unix - timestamp).abs() > TIMESTAMP_TOLERANCE_SECS {
        return false;
    }
    let mut signed =
        Vec::with_capacity(webhook_id.len() + webhook_timestamp.len() + raw_body.len() + 2);
    signed.extend_from_slice(webhook_id.as_bytes());
    signed.push(b'.');
    signed.extend_from_slice(webhook_timestamp.as_bytes());
    signed.push(b'.');
    signed.extend_from_slice(raw_body);
    for entry in webhook_signature.split(' ') {
        let Some((version, candidate)) = entry.split_once(',') else {
            continue;
        };
        if version != "v1" {
            continue;
        }
        let Ok(candidate_bytes) = base64::engine::general_purpose::STANDARD.decode(candidate)
        else {
            continue;
        };
        let Ok(mut mac) = HmacSha256::new_from_slice(secret.as_bytes()) else {
            return false;
        };
        mac.update(&signed);
        // `verify_slice` compares in constant time.
        if mac.verify_slice(&candidate_bytes).is_ok() {
            return true;
        }
    }
    false
}
