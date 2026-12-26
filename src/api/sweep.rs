//! Sweep-confirmation request validation (split from `api.rs` for the
//! Rust quality-gate file-size ratchet; behaviour unchanged).

use axum::{http::StatusCode, Json};
use serde::Deserialize;
use serde_json::Value;
use sweeproute_core::evm::parse_bytes32;

use super::session::err;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ConfirmSweepReq {
    #[serde(default)]
    pub(super) tx_hash: Option<String>,
}

pub(super) fn required_confirm_tx_hash(
    body: &ConfirmSweepReq,
) -> Result<&str, (StatusCode, Json<Value>)> {
    let tx_hash = body
        .tx_hash
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            err(
                StatusCode::BAD_REQUEST,
                "txHash is required (confirm-without-tx is forbidden)",
            )
        })?;
    parse_bytes32(tx_hash).map_err(|e| err(StatusCode::BAD_REQUEST, e.to_string()))?;
    Ok(tx_hash)
}
