//! Relayer submission for unsigned `sweepMany()` calldata (split
//! from `sweeper.rs` for the C16 line-cap ratchet; behaviour
//! unchanged by the move).
//!
//! The relayer is gas-only: it cannot redirect funds, because the
//! calldata it broadcasts is the exact batch calldata the node
//! built and verified against core terms.

use sweeproute_core::evm::parse_bytes32;

/// Distinguishes definite pre-broadcast rejections (safe to requeue) from ambiguous outcomes
/// (timeout/drop/5xx/bad JSON) which MUST transition to `submission_unknown` without requeuing.
#[derive(Debug, PartialEq, Eq)]
pub enum RelayerSubmitError {
    DefiniteReject(String),
    Ambiguous(String),
}

impl std::fmt::Display for RelayerSubmitError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::DefiniteReject(m) => write!(f, "definite reject: {m}"),
            Self::Ambiguous(m) => write!(f, "ambiguous outcome: {m}"),
        }
    }
}

/// Extract a short, log-safe reason from a relayer error body: prefer a
/// JSON `error`/`message` string, else the raw text; control characters
/// stripped, length capped. Never echoes credentials: relayer error
/// bodies must not contain them, and the cap bounds any leak.
pub fn sanitize_relayer_reason(body: &str) -> String {
    let raw = serde_json::from_str::<serde_json::Value>(body)
        .ok()
        .and_then(|v| {
            ["error", "message", "reason"]
                .iter()
                .find_map(|k| v.get(k).and_then(|x| x.as_str()).map(str::to_string))
        })
        .unwrap_or_else(|| body.to_string());
    // The reason is stored and sent in sweep.failed webhooks, so strip
    // anything URL- or token-shaped before it can leave the node.
    raw.split_whitespace()
        .map(|w| {
            if w.contains("://") || w.len() > 40 {
                "[redacted]"
            } else {
                w
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .filter(|c| !c.is_control())
        .take(300)
        .collect::<String>()
        .trim()
        .to_string()
}

/// Submits unsigned `sweepMany()` calldata to an external gas-only relayer service (`RELAYER_URL`)
/// with a deterministic batch `idempotency_key` and optional Bearer `RELAYER_AUTH_TOKEN`.
pub async fn submit_batch_via_relayer_idempotent(
    http: &reqwest::Client,
    relayer_url: &str,
    relayer_auth_token: Option<&str>,
    idempotency_key: &str,
    chain_id: u64,
    factory_address: &str,
    calldata: &str,
) -> Result<String, RelayerSubmitError> {
    let mut req = http
        .post(relayer_url)
        .header("Idempotency-Key", idempotency_key)
        .json(&serde_json::json!({
            "idempotencyKey": idempotency_key,
            "chainId": chain_id,
            "to": factory_address,
            "value": "0",
            "data": calldata,
        }));
    if let Some(tok) = relayer_auth_token.map(str::trim).filter(|s| !s.is_empty()) {
        req = req.bearer_auth(tok);
    }

    let resp = req
        .send()
        .await
        .map_err(|e| RelayerSubmitError::Ambiguous(format!("relayer HTTP error: {e}")))?;
    let status = resp.status();
    if !status.is_success() {
        // Capture the relayer's own reason (sanitized, truncated): a bare
        // "HTTP 422" left operators blind to revert vs gas vs allowlist.
        let body = resp.text().await.unwrap_or_default();
        let reason = sanitize_relayer_reason(&body);
        let suffix = if reason.is_empty() {
            String::new()
        } else {
            format!(": {reason}")
        };
        if status.is_client_error()
            && status != reqwest::StatusCode::REQUEST_TIMEOUT
            && status != reqwest::StatusCode::CONFLICT
            && status != reqwest::StatusCode::TOO_MANY_REQUESTS
        {
            return Err(RelayerSubmitError::DefiniteReject(format!(
                "relayer rejected batch: HTTP {status}{suffix}"
            )));
        }
        return Err(RelayerSubmitError::Ambiguous(format!(
            "relayer ambiguous HTTP {status}{suffix}"
        )));
    }
    let val: serde_json::Value = resp
        .json()
        .await
        .map_err(|e| RelayerSubmitError::Ambiguous(format!("relayer JSON decode error: {e}")))?;
    let tx_hash = val.get("txHash").and_then(|v| v.as_str()).ok_or_else(|| {
        RelayerSubmitError::Ambiguous("relayer response missing txHash".to_string())
    })?;
    parse_bytes32(tx_hash)
        .map_err(|e| RelayerSubmitError::Ambiguous(format!("invalid relayer txHash: {e}")))?;
    Ok(tx_hash.to_lowercase())
}
