//! Sync transport helpers: shadow envelope parsing and endpoint
//! hardening, split from mod.rs for the line cap.

use serde::Deserialize;

use super::WireConfig;

/// Shadow `GET /operator/config` answers an envelope
/// `{epoch, config, signatureHex}`. A bare wire config or any
/// other shape is rejected without touching the cache.
pub(super) fn parse_sync_body(body: &[u8]) -> Result<WireConfig, String> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    struct Envelope {
        epoch: u64,
        config: WireConfig,
        signature_hex: String,
    }
    let envelope: Envelope =
        serde_json::from_slice(body).map_err(|e| format!("invalid signed config envelope: {e}"))?;
    if envelope.epoch != envelope.config.epoch
        || envelope.signature_hex != envelope.config.signature_hex
    {
        return Err("signed config envelope epoch/signature mismatch".to_string());
    }
    Ok(envelope.config)
}

/// The config-read credential travels only over HTTPS, except an
/// explicit loopback endpoint for local testnet proof.
pub(super) fn validate_sync_endpoint(base: &str) -> Result<(), String> {
    // No userinfo, query, fragment, whitespace or backslash: the
    // credential must go to exactly the host the operator wrote,
    // with `/operator/config` appended to a plain path prefix.
    let authority = base.split("://").nth(1).unwrap_or_default();
    let host_part = authority.split('/').next().unwrap_or_default();
    if base
        .chars()
        .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '?' | '#' | '\\'))
        || host_part.is_empty()
        || host_part.contains('@')
    {
        return Err(format!(
            "refusing to send operator key to malformed cloud endpoint {base}"
        ));
    }
    let lower = base.to_ascii_lowercase();
    if lower.starts_with("https://") {
        return Ok(());
    }
    let loopback = ["http://127.0.0.1", "http://localhost", "http://[::1]"]
        .iter()
        .any(|prefix| {
            lower == *prefix
                || lower
                    .strip_prefix(prefix)
                    .is_some_and(|rest| rest.starts_with(':') || rest.starts_with('/'))
        });
    if loopback {
        return Ok(());
    }
    Err(format!(
        "refusing to send operator key to non-HTTPS cloud endpoint {base}"
    ))
}
