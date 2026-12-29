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
///
/// Replacement (library-first audit of the cloud-communication
/// path): scheme, userinfo and host extraction used to be
/// hand-rolled string splitting (`split("://")`, `split('/')`).
/// They now come from the `url` crate parser, the same library
/// the checkout link builders already use. The rejection rules
/// around the parser are domain/security rules with no library
/// equivalent and are kept verbatim: no whitespace, control,
/// query, fragment or backslash character anywhere (the `url`
/// parser would silently strip or reinterpret some of those,
/// so they are refused before it runs), no userinfo, and an
/// explicit loopback allowlist for plain HTTP. The parser is
/// stricter than the old splitting in one direction only: a
/// malformed port or host now fails closed here instead of
/// failing later at request time.
pub(super) fn validate_sync_endpoint(base: &str) -> Result<(), String> {
    if base
        .chars()
        .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '?' | '#' | '\\'))
    {
        return Err(format!(
            "refusing to send operator key to malformed cloud endpoint {base}"
        ));
    }
    let parsed = url::Url::parse(base)
        .map_err(|_| format!("refusing to send operator key to malformed cloud endpoint {base}"))?;
    if !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.host_str().is_none_or(|host| host.is_empty())
    {
        return Err(format!(
            "refusing to send operator key to malformed cloud endpoint {base}"
        ));
    }
    if parsed.scheme() == "https" {
        return Ok(());
    }
    let loopback = parsed.scheme() == "http"
        && matches!(
            parsed.host_str(),
            Some("127.0.0.1" | "localhost" | "::1" | "[::1]")
        );
    if loopback {
        return Ok(());
    }
    Err(format!(
        "refusing to send operator key to non-HTTPS cloud endpoint {base}"
    ))
}
