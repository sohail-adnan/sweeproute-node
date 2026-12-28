//! x402 API handlers for agent payments challenge/response.

use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    Json,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::x402::{X402Challenge, X402Error, X402Response, X402TermsResponse};
use crate::{NodeState};

/// Request to create x402 challenge for a payment.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct X402ChallengeRequest {
    /// Payment ID to create challenge for
    pub payment_id: Uuid,
}

/// Response with x402 challenge and terms.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct X402ChallengeResponse {
    /// Challenge payload
    pub challenge: X402Challenge,
    /// Machine-readable payment terms
    pub terms: serde_json::Value,
    /// Deposit address
    pub deposit_address: String,
    /// Expected amounts
    pub gross_amount: String,
    pub platform_fee: String,
    pub operator_fee: String,
    pub net_amount: String,
}

/// Request to submit x402 response (signed challenge).
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct X402SubmitRequest {
    /// Payment ID
    pub payment_id: Uuid,
    /// Signed response
    pub response: X402Response,
}

/// Response after successful x402 verification.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct X402SubmitResponse {
    /// Payment ID
    pub payment_id: Uuid,
    /// Verification status
    pub verified: bool,
    /// Message
    pub message: String,
}

/// Create x402 challenge for a payment (402 with machine-readable terms).
#[cfg(feature = "x402")]
pub async fn create_x402_challenge(
    State(state): State<std::sync::Arc<NodeState>>,
    headers: HeaderMap,
    Json(req): Json<X402ChallengeRequest>,
) -> Result<(StatusCode, Json<X402ChallengeResponse>), (StatusCode, Json<serde_json::Value>)> {
    use super::session::require_auth;
    let _claims = require_auth(&state, &headers).await?;

    // Fetch payment details
    let payment = state
        .db
        .get_payment(req.payment_id)
        .await
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": format!("database error: {e}") })),
            )
        })?
        .ok_or_else(|| {
            (
                StatusCode::NOT_FOUND,
                Json(serde_json::json!({ "error": "payment not found" })),
            )
        })?;

    // Only create challenges for payments that are still open
    if payment.status != "open" {
        return Err((
            StatusCode::CONFLICT,
            Json(serde_json::json!({ "error": format!("payment is {}, only open payments can have challenges", payment.status) })),
        ));
    }

    // Create challenge
    let challenge = X402Challenge::new(
        req.payment_id,
        &payment.base_amount,
        &payment.token_address,
        payment.chain_id as u64,
    );

    // Build machine-readable terms
    let terms = serde_json::json!({
        "paymentId": payment.id,
        "orderId": payment.order_id,
        "chainId": payment.chain_id,
        "tokenAddress": payment.token_address,
        "tokenSymbol": payment.token_symbol,
        "depositAddress": payment.deposit_address,
        "baseAmount": payment.base_amount,
        "expectedAmount": payment.expected_amount,
        "receivedAmount": payment.received_amount,
        "platformFee": payment.platform_fee,
        "operatorFee": payment.operator_fee,
        "netAmount": payment.net_amount,
        "feePayerMode": payment.fee_payer_mode,
        "status": payment.status,
        "confirmations": payment.confirmations,
        "createdAt": payment.created_at,
        "expiresAt": payment.expires_at,
    });

    Ok((
        StatusCode::OK,
        Json(X402ChallengeResponse {
            challenge,
            terms,
            deposit_address: payment.deposit_address,
            gross_amount: payment.expected_amount,
            platform_fee: payment.platform_fee,
            operator_fee: payment.operator_fee,
            net_amount: payment.net_amount,
        }),
    ))
}

/// Submit x402 response and verify signature.
#[cfg(feature = "x402")]
pub async fn submit_x402_response(
    State(state): State<std::sync::Arc<NodeState>>,
    headers: HeaderMap,
    Json(req): Json<X402SubmitRequest>,
) -> Result<(StatusCode, Json<X402SubmitResponse>), (StatusCode, Json<serde_json::Value>)> {
    use super::session::require_auth;
    let _claims = require_auth(&state, &headers).await?;

    // Fetch payment
    let payment = state
        .db
        .get_payment(req.payment_id)
        .await
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": format!("database error: {e}") })),
            )
        })?
        .ok_or_else(|| {
            (
                StatusCode::NOT_FOUND,
                Json(serde_json::json!({ "error": "payment not found" })),
            )
        })?;

    // Check if challenge has been used (replay protection)
    // Note: This would need a database table to track used nonces
    // For now, we'll check if payment status is still open
    if payment.status != "open" {
        return Err((
            StatusCode::CONFLICT,
            Json(serde_json::json!({ "error": format!("payment is {}, verification not allowed", payment.status) })),
        ));
    }

    // Verify payment ID matches
    if req.response.payment_id != req.payment_id {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "paymentId mismatch" })),
        ));
    }

    // Reconstruct challenge from payment details
    let challenge = X402Challenge::new(
        req.payment_id,
        &payment.base_amount,
        &payment.token_address,
        payment.chain_id as u64,
    );

    // Check if challenge is expired
    if challenge.is_expired() {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "challenge expired" })),
        ));
    }

    // Verify signature
    match req.response.verify(&challenge) {
        Ok(true) => {
            // Mark nonce as used (would need DB table for this)
            // For now, just return success
            Ok((
                StatusCode::OK,
                Json(X402SubmitResponse {
                    payment_id: req.payment_id,
                    verified: true,
                    message: "x402 verification successful".to_string(),
                }),
            ))
        }
        Ok(false) => Err((
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({ "error": "signature verification failed" })),
        )),
        Err(X402Error::FeatureDisabled) => Err((
            StatusCode::SERVICE_UNAVAILABLE,
            Json(serde_json::json!({ "error": "x402 feature disabled" })),
        )),
        Err(e) => Err((
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": e.to_string() })),
        )),
    }
}

/// Mount x402 routes.
#[cfg(feature = "x402")]
pub fn mount_x402_routes(router: axum::Router<std::sync::Arc<NodeState>>) -> axum::Router<std::sync::Arc<NodeState>> {
    use axum::routing::{get, post};
    router
        .route("/api/x402/challenge", post(create_x402_challenge))
        .route("/api/x402/verify", post(submit_x402_response))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn test_x402_challenge_request_deserialization() {
        let json_data = json!({
            "paymentId": "550e8400-e29b-41d4-a716-446655440000"
        });
        let req: X402ChallengeRequest = serde_json::from_value(json_data).unwrap();
        assert_eq!(
            req.payment_id,
            Uuid::parse_str("550e8400-e29b-41d4-a716-446655440000").unwrap()
        );
    }

    #[test]
    fn test_x402_submit_request_deserialization() {
        let payment_id = Uuid::parse_str("550e8400-e29b-41d4-a716-446655440000").unwrap();
        let payment_id_str = payment_id.to_string();
        let json_data = json!({
            "paymentId": payment_id_str,
            "response": {
                "paymentId": payment_id_str,
                "nonce": "x402_123_456",
                "signature": [1, 2, 3, 4],
                "publicKey": [5, 6, 7, 8]
            }
        });
        let req: X402SubmitRequest = serde_json::from_value(json_data).unwrap();
        assert_eq!(req.payment_id, payment_id);
        assert_eq!(req.response.payment_id, payment_id);
        assert_eq!(req.response.nonce, "x402_123_456");
    }

    #[test]
    fn test_x402_submit_response_serialization() {
        let payment_id = Uuid::parse_str("550e8400-e29b-41d4-a716-446655440000").unwrap();
        let response = X402SubmitResponse {
            payment_id,
            verified: true,
            message: "verification successful".to_string(),
        };
        let json = serde_json::to_value(&response).unwrap();
        assert_eq!(json["paymentId"], payment_id.to_string());
        assert_eq!(json["verified"], true);
        assert_eq!(json["message"], "verification successful");
    }
}
