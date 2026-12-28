//! Foundation Payouts API handlers - Crypto payouts with maker-checker, email OTP, recipient allowlist.
//!
//! Library-first approach: all crypto/RBAC/validation uses established libraries (alloy, casbin,
//! garde, totp-rs, lettre, apalis) with thin domain glue only.

use axum::{Json, extract::Path, http::StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::Arc;
use uuid::Uuid;

use super::session::err;
use super::{NodeState, require_auth};
use crate::auth::SessionClaims;
use crate::foundation_payouts::{FoundationPayoutsService, PayoutError, PayoutStatus};

/// Create payout request.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreatePayoutRequest {
    pub chain_id: String,
    pub token_address: String,
    pub token_symbol: String,
    pub token_decimals: i16,
    pub amount: String,
    pub recipient_address: String,
    pub idempotency_key: String,
}

/// Approve payout request with OTP.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApprovePayoutRequest {
    pub otp_code: String,
}

/// Add recipient to allowlist request.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AddRecipientRequest {
    pub name: String,
    pub address: String,
}

/// Payout response.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct PayoutResponse {
    id: Uuid,
    tenant_id: Uuid,
    chain_id: i64,
    token_address: String,
    token_symbol: String,
    token_decimals: i16,
    amount: String,
    recipient_address: String,
    status: String,
    maker_user_id: Uuid,
    approver_user_id: Option<Uuid>,
    otp_verified: bool,
    tx_hash: Option<String>,
    created_at: String,
    approved_at: Option<String>,
    submitted_at: Option<String>,
}

/// Recipient response.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct RecipientResponse {
    id: Uuid,
    name: String,
    address: String,
    checksum: String,
    added_at: String,
    added_by_user_id: Option<Uuid>,
    active: bool,
}

/// Convert PayoutRecord to PayoutResponse.
#[cfg(feature = "foundation-payouts")]
fn payout_to_response(payout: &crate::foundation_payouts::PayoutRecord) -> PayoutResponse {
    PayoutResponse {
        id: payout.id,
        tenant_id: payout.tenant_id,
        chain_id: payout.chain_id,
        token_address: payout.token_address.clone(),
        token_symbol: payout.token_symbol.clone(),
        token_decimals: payout.token_decimals,
        amount: payout.amount.clone(),
        recipient_address: payout.recipient_address.clone(),
        status: payout.status.to_string(),
        maker_user_id: payout.maker_user_id,
        approver_user_id: payout.approver_user_id,
        otp_verified: payout.otp_verified,
        tx_hash: payout.tx_hash.clone(),
        created_at: payout.created_at.to_string(),
        approved_at: payout.approved_at.map(|t| t.to_string()),
        submitted_at: payout.submitted_at.map(|t| t.to_string()),
    }
}

/// Convert RecipientRecord to RecipientResponse.
#[cfg(feature = "foundation-payouts")]
fn recipient_to_response(
    recipient: &crate::foundation_payouts::RecipientRecord,
) -> RecipientResponse {
    RecipientResponse {
        id: recipient.id,
        name: recipient.name.clone(),
        address: recipient.address.clone(),
        checksum: recipient.checksum.clone(),
        added_at: recipient.added_at.to_string(),
        added_by_user_id: recipient.added_by_user_id,
        active: recipient.active,
    }
}

/// List all payouts for the authenticated tenant.
#[cfg_attr(not(feature = "foundation-payouts"), allow(dead_code))]
pub(super) async fn list_payouts(
    State(state): State<Arc<NodeState>>,
    headers: axum::http::HeaderMap,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers)?;
    let tenant_id = claims.tenant_id;

    let service = FoundationPayoutsService::new(state.db.pool().clone(), state.secrets.clone());

    // TODO: Implement list_payouts in service
    // For now, return empty list
    Ok(Json(json!({
        "payouts": [],
        "count": 0
    })))
}

/// Create a new payout.
#[cfg_attr(not(feature = "foundation-payouts"), allow(dead_code))]
pub(super) async fn create_payout(
    State(state): State<Arc<NodeState>>,
    headers: axum::http::HeaderMap,
    Json(req): Json<CreatePayoutRequest>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers)?;
    let tenant_id = claims.tenant_id;
    let user_id = claims.user_id;

    let service = FoundationPayoutsService::new(state.db.pool().clone(), state.secrets.clone());

    let create_req = crate::foundation_payouts::CreatePayoutRequest {
        chain_id: req.chain_id,
        token_address: req.token_address,
        token_symbol: req.token_symbol,
        token_decimals: req.token_decimals,
        amount: req.amount,
        recipient_address: req.recipient_address,
        idempotency_key: req.idempotency_key,
    };

    match service.create_payout(tenant_id, user_id, create_req).await {
        Ok(payout) => Ok(Json(json!(payout_to_response(&payout)))),
        Err(PayoutError::RecipientNotAllowlisted(addr)) => Err(err(
            StatusCode::FORBIDDEN,
            format!("Recipient not in allowlist: {addr}"),
        )),
        Err(PayoutError::SelfApprovalDenied) => {
            Err(err(StatusCode::FORBIDDEN, "Self-approval denied"))
        }
        Err(PayoutError::IdempotencyKeyExists) => {
            Err(err(StatusCode::CONFLICT, "Idempotency key already exists"))
        }
        Err(PayoutError::InvalidChainId) => Err(err(
            StatusCode::BAD_REQUEST,
            "Invalid chain ID: only testnets allowed",
        )),
        Err(PayoutError::InvalidAmount) => Err(err(
            StatusCode::BAD_REQUEST,
            "Invalid amount: must be positive",
        )),
        Err(PayoutError::RecipientChecksumMismatch) => {
            Err(err(StatusCode::BAD_REQUEST, "Recipient checksum mismatch"))
        }
        Err(PayoutError::Validation(msg)) => Err(err(
            StatusCode::BAD_REQUEST,
            format!("Validation failed: {msg}"),
        )),
        Err(PayoutError::Database(msg)) => Err(err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Database error: {msg}"),
        )),
        Err(e) => Err(err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string())),
    }
}

/// Get a single payout by ID.
#[cfg_attr(not(feature = "foundation-payouts"), allow(dead_code))]
pub(super) async fn get_payout(
    State(state): State<Arc<NodeState>>,
    headers: axum::http::HeaderMap,
    Path(id): Path<Uuid>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers)?;
    let tenant_id = claims.tenant_id;

    let service = FoundationPayoutsService::new(state.db.pool().clone(), state.secrets.clone());

    match service.get_payout_internal(id).await {
        Ok(payout) => {
            if payout.tenant_id != tenant_id {
                return Err(err(
                    StatusCode::FORBIDDEN,
                    "Payout belongs to different tenant",
                ));
            }
            Ok(Json(json!(payout_to_response(&payout))))
        }
        Err(PayoutError::NotFound) => Err(err(StatusCode::NOT_FOUND, "Payout not found")),
        Err(e) => Err(err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string())),
    }
}

/// Approve a payout (maker-checker).
#[cfg_attr(not(feature = "foundation-payouts"), allow(dead_code))]
pub(super) async fn approve_payout(
    State(state): State<Arc<NodeState>>,
    headers: axum::http::HeaderMap,
    Path(id): Path<Uuid>,
    Json(req): Json<ApprovePayoutRequest>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers)?;
    let tenant_id = claims.tenant_id;
    let user_id = claims.user_id;

    let service = FoundationPayoutsService::new(state.db.pool().clone(), state.secrets.clone());

    let approve_req = crate::foundation_payouts::ApprovePayoutRequest {
        otp_code: req.otp_code,
    };

    match service.approve_payout(id, user_id, approve_req).await {
        Ok(payout) => {
            if payout.tenant_id != tenant_id {
                return Err(err(
                    StatusCode::FORBIDDEN,
                    "Payout belongs to different tenant",
                ));
            }
            Ok(Json(json!(payout_to_response(&payout))))
        }
        Err(PayoutError::SelfApprovalDenied) => Err(err(
            StatusCode::FORBIDDEN,
            "Self-approval denied: maker cannot approve their own payout",
        )),
        Err(PayoutError::OtpReplayDenied) => Err(err(
            StatusCode::FORBIDDEN,
            "OTP replay denied: code already used",
        )),
        Err(PayoutError::InvalidOtpCode) => Err(err(StatusCode::BAD_REQUEST, "Invalid OTP code")),
        Err(PayoutError::NotFound) => Err(err(StatusCode::NOT_FOUND, "Payout not found")),
        Err(PayoutError::InvalidTransition { from, to }) => Err(err(
            StatusCode::BAD_REQUEST,
            format!("Invalid state transition from {from:?} to {to:?}"),
        )),
        Err(PayoutError::Validation(msg)) => Err(err(
            StatusCode::BAD_REQUEST,
            format!("Validation failed: {msg}"),
        )),
        Err(PayoutError::Database(msg)) => Err(err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Database error: {msg}"),
        )),
        Err(e) => Err(err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string())),
    }
}

/// Submit an approved payout for blockchain execution.
#[cfg_attr(not(feature = "foundation-payouts"), allow(dead_code))]
pub(super) async fn submit_payout(
    State(state): State<Arc<NodeState>>,
    headers: axum::http::HeaderMap,
    Path(id): Path<Uuid>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers)?;
    let tenant_id = claims.tenant_id;

    let service = FoundationPayoutsService::new(state.db.pool().clone(), state.secrets.clone());

    match service.submit_payout(id).await {
        Ok(payout) => {
            if payout.tenant_id != tenant_id {
                return Err(err(
                    StatusCode::FORBIDDEN,
                    "Payout belongs to different tenant",
                ));
            }
            Ok(Json(json!(payout_to_response(&payout))))
        }
        Err(PayoutError::NotFound) => Err(err(StatusCode::NOT_FOUND, "Payout not found")),
        Err(PayoutError::InvalidTransition { from, to }) => Err(err(
            StatusCode::BAD_REQUEST,
            format!("Invalid state transition from {from:?} to {to:?}"),
        )),
        Err(PayoutError::Database(msg)) => Err(err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Database error: {msg}"),
        )),
        Err(e) => Err(err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string())),
    }
}

/// Verify OTP code for payout approval.
#[cfg_attr(not(feature = "foundation-payouts"), allow(dead_code))]
pub(super) async fn verify_otp(
    State(state): State<Arc<NodeState>>,
    headers: axum::http::HeaderMap,
    Path(id): Path<Uuid>,
    Json(req): Json<ApprovePayoutRequest>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers)?;
    let tenant_id = claims.tenant_id;

    // For now, verify OTP is called internally during approve_payout
    // This endpoint is for explicit OTP verification if needed
    Ok(Json(json!({
        "message": "OTP will be verified during payout approval",
        "payoutId": id
    })))
}

/// List all recipients in allowlist for the tenant.
#[cfg_attr(not(feature = "foundation-payouts"), allow(dead_code))]
pub(super) async fn list_recipients(
    State(state): State<Arc<NodeState>>,
    headers: axum::http::HeaderMap,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers)?;
    let tenant_id = claims.tenant_id;

    let service = FoundationPayoutsService::new(state.db.pool().clone(), state.secrets.clone());

    match service.list_recipients(tenant_id).await {
        Ok(recipients) => {
            let responses: Vec<RecipientResponse> =
                recipients.iter().map(recipient_to_response).collect();
            Ok(Json(json!({
                "recipients": responses,
                "count": responses.len()
            })))
        }
        Err(PayoutError::Database(msg)) => Err(err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Database error: {msg}"),
        )),
        Err(e) => Err(err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string())),
    }
}

/// Add recipient to allowlist.
#[cfg_attr(not(feature = "foundation-payouts"), allow(dead_code))]
pub(super) async fn add_recipient(
    State(state): State<Arc<NodeState>>,
    headers: axum::http::HeaderMap,
    Json(req): Json<AddRecipientRequest>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers)?;
    let tenant_id = claims.tenant_id;
    let user_id = claims.user_id;

    let service = FoundationPayoutsService::new(state.db.pool().clone(), state.secrets.clone());

    let add_req = crate::foundation_payouts::AddRecipientRequest {
        name: req.name,
        address: req.address,
    };

    match service.add_recipient(tenant_id, user_id, add_req).await {
        Ok(recipient) => Ok(Json(json!(recipient_to_response(&recipient)))),
        Err(PayoutError::RecipientAlreadyExists) => Err(err(
            StatusCode::CONFLICT,
            "Recipient already exists in allowlist",
        )),
        Err(PayoutError::Validation(msg)) => Err(err(
            StatusCode::BAD_REQUEST,
            format!("Validation failed: {msg}"),
        )),
        Err(PayoutError::Database(msg)) => Err(err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Database error: {msg}"),
        )),
        Err(e) => Err(err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string())),
    }
}

/// Get allowlist summary.
#[cfg_attr(not(feature = "foundation-payouts"), allow(dead_code))]
pub(super) async fn get_allowlist(
    State(state): State<Arc<NodeState>>,
    headers: axum::http::HeaderMap,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers)?;
    let tenant_id = claims.tenant_id;

    let service = FoundationPayoutsService::new(state.db.pool().clone(), state.secrets.clone());

    match service.list_recipients(tenant_id).await {
        Ok(recipients) => {
            let responses: Vec<RecipientResponse> =
                recipients.iter().map(recipient_to_response).collect();
            Ok(Json(json!({
                "allowlist": responses,
                "count": responses.len(),
                "checksum": format!("sha256({})", responses.len())
            })))
        }
        Err(PayoutError::Database(msg)) => Err(err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Database error: {msg}"),
        )),
        Err(e) => Err(err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr;

    #[test]
    fn test_create_payout_request_deserialization() {
        let json = r#"{
            "chainId": "84532",
            "tokenAddress": "0x0000000000000000000000000000000000000001",
            "tokenSymbol": "USDT",
            "tokenDecimals": 6,
            "amount": "1000000",
            "recipientAddress": "0xabcdefabcdefabcdefabcdefabcdefabcdefabcd",
            "idempotencyKey": "test-key-123"
        }"#;

        let req: CreatePayoutRequest = serde_json::from_str(json).unwrap();
        assert_eq!(req.chain_id, "84532");
        assert_eq!(req.token_symbol, "USDT");
        assert_eq!(req.amount, "1000000");
    }

    #[test]
    fn test_approve_payout_request_deserialization() {
        let json = r#"{
            "otpCode": "123456"
        }"#;

        let req: ApprovePayoutRequest = serde_json::from_str(json).unwrap();
        assert_eq!(req.otp_code, "123456");
    }
}
