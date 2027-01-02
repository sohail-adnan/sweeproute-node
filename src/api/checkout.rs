//! Payment listing and public checkout handlers for the HTTP API.

use std::sync::Arc;

use axum::{
    extract::{Path, State},
    http::{header, StatusCode},
    response::Response,
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

use super::{err, require_auth, require_tenant_perm, resolve_chain_token, NodeState};

/// Shared load for the public checkout reads: fetch the payment,
/// reject a non-positive chain id, and resolve the chain's pinned
/// token. Returns the payment and the allowed token address.
async fn load_public_payment(
    state: &NodeState,
    payment_id: Uuid,
) -> Result<(crate::db::PaymentRecord, String), (StatusCode, Json<Value>)> {
    let payment = state
        .db
        .get_public_checkout(payment_id)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "payment not found"))?;
    if payment.chain_id <= 0 {
        return Err(err(StatusCode::BAD_REQUEST, "invalid payment chain id"));
    }
    let (allowed_token, _, _) = resolve_chain_token(state, payment.chain_id as u64)?;
    Ok((payment, allowed_token))
}

#[utoipa::path(
    get,
    path = "/api/payments",
    tag = "invoices",
    responses(
        (status = 200, description = "Payments visible to the session", body = super::openapi::PaymentListResponse),
        (status = 401, description = "Missing or invalid session", body = super::openapi::ErrorResponse),
        (status = 403, description = "Insufficient role", body = super::openapi::ErrorResponse)
    ),
    security(("session_bearer" = []))
)]
pub(super) async fn list_payments(
    State(state): State<Arc<NodeState>>,
    headers: axum::http::HeaderMap,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    let Ok(role) = claims.role.parse::<crate::rbac::Role>() else {
        return Err(err(StatusCode::FORBIDDEN, "insufficient role"));
    };
    let list = if role.is_tenant_scoped() {
        require_tenant_perm(
            &state,
            &claims,
            crate::rbac::Resource::Invoice,
            crate::rbac::Action::Read,
            "insufficient role",
        )
        .await?;
        state
            .db
            .list_payments_for_scope(claims.tenant_id, true, 100)
            .await
            .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    } else {
        let all = state
            .db
            .list_payments(claims.tenant_id, 100)
            .await
            .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        let mut visible = Vec::new();
        for payment in all {
            if crate::rbac::authorize_project(
                &state.db,
                &claims,
                crate::rbac::Resource::Invoice,
                crate::rbac::Action::Read,
                payment.project_id,
            )
            .await
            {
                visible.push(payment);
            }
        }
        visible
    };
    let payments: Vec<Value> = list.iter().map(payment_with_split).collect();
    Ok(Json(json!({ "payments": payments })))
}

#[utoipa::path(
    get,
    path = "/api/checkout/{id}",
    tag = "checkout",
    params(("id" = Uuid, Path, description = "Payment id")),
    responses(
        (status = 200, description = "Public checkout state for one payment", body = super::openapi::CheckoutResponse),
        (status = 404, description = "Payment not found", body = super::openapi::ErrorResponse)
    )
)]
pub(super) async fn public_checkout(
    State(state): State<Arc<NodeState>>,
    Path(payment_id): Path<Uuid>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let (payment, allowed_token) = load_public_payment(&state, payment_id).await?;
    crate::qr::validate_qr_chain_token(&payment, &allowed_token)
        .map_err(|msg| err(StatusCode::BAD_REQUEST, msg))?;
    // Server is the only remaining-amount authority; the checkout UI must
    // never recompute it from expected/received (partial-payment drift).
    let remaining = crate::qr::remaining_amount(&payment.expected_amount, &payment.received_amount)
        .map_err(|msg| err(StatusCode::INTERNAL_SERVER_ERROR, msg))?;
    let mut payment = serde_json::to_value(payment)
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let Some(fields) = payment.as_object_mut() else {
        return Err(err(
            StatusCode::INTERNAL_SERVER_ERROR,
            "invalid checkout response",
        ));
    };
    fields.insert("remainingAmount".to_string(), json!(remaining.to_string()));
    Ok(Json(json!({ "payment": payment })))
}

#[derive(Deserialize)]
pub(crate) struct QrQuery {
    #[serde(default)]
    mode: Option<String>,
}

#[utoipa::path(
    get,
    path = "/api/checkout/{id}/qr.svg",
    tag = "checkout",
    params(
        ("id" = Uuid, Path, description = "Payment id"),
        ("mode" = Option<String>, Query, description = "QR render mode")
    ),
    responses(
        (status = 200, description = "Checkout QR code as SVG", body = String, content_type = "image/svg+xml"),
        (status = 404, description = "Payment not found", body = super::openapi::ErrorResponse)
    )
)]
pub(super) async fn public_checkout_qr_svg(
    State(state): State<Arc<NodeState>>,
    Path(payment_id): Path<Uuid>,
    axum::extract::Query(q): axum::extract::Query<QrQuery>,
) -> Result<Response, (StatusCode, Json<Value>)> {
    let (payment, allowed_token) = load_public_payment(&state, payment_id).await?;
    let mode = crate::qr::QrMode::from_query(q.mode.as_deref());
    let svg_body = crate::qr::render_checkout_qr_svg_for_allowed_token(
        &payment,
        mode,
        time::OffsetDateTime::now_utc(),
        &allowed_token,
    )
    .map_err(|(kind, msg)| {
        let status = match kind {
            crate::qr::QrRenderError::NotPayable => StatusCode::CONFLICT,
            crate::qr::QrRenderError::InvalidInput => StatusCode::BAD_REQUEST,
            crate::qr::QrRenderError::EncodeFailed => StatusCode::INTERNAL_SERVER_ERROR,
        };
        err(status, msg)
    })?;
    let resp = Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "image/svg+xml; charset=utf-8")
        .header(header::CACHE_CONTROL, "no-store")
        .body(axum::body::Body::from(svg_body))
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(resp)
}

/// One payment plus its exact split. The split fields already exist on
/// the row (net, operator fee, platform fee); this names them for the
/// dashboard split rail so merchant + operator + platform = gross.
pub(super) fn payment_with_split(payment: &crate::db::PaymentRecord) -> Value {
    let mut value = serde_json::to_value(payment).unwrap_or_else(|_| json!({}));
    if let Some(fields) = value.as_object_mut() {
        fields.insert(
            "split".to_string(),
            json!({
                "gross": payment.expected_amount,
                "merchant": payment.net_amount,
                "operator": payment.operator_fee,
                "platform": payment.platform_fee,
            }),
        );
    }
    value
}

#[cfg(test)]
mod split_tests {
    use super::payment_with_split;

    #[test]
    fn split_names_merchant_operator_platform_and_sums_to_gross() {
        let payment = crate::db::PaymentRecord {
            id: uuid::Uuid::new_v4(),
            project_id: uuid::Uuid::new_v4(),
            chain_id: 84532,
            token_address: "0x0000000000000000000000000000000000000001".to_string(),
            token_symbol: "USDC".to_string(),
            token_decimals: 6,
            deposit_address: "0x0000000000000000000000000000000000000002".to_string(),
            order_id: "inv-1".to_string(),
            base_amount: "10000000".to_string(),
            expected_amount: "10000000".to_string(),
            received_amount: "10000000".to_string(),
            platform_fee: "1100000".to_string(),
            operator_fee: "200000".to_string(),
            net_amount: "8700000".to_string(),
            fee_payer_mode: "merchant_absorbs".to_string(),
            status: "complete".to_string(),
            confirmations: 12,
            expires_at: time::OffsetDateTime::now_utc(),
            created_at: time::OffsetDateTime::now_utc(),
        };
        let value = payment_with_split(&payment);
        let split = &value["split"];
        assert_eq!(split["merchant"], "8700000");
        assert_eq!(split["operator"], "200000");
        assert_eq!(split["platform"], "1100000");
        let sum: u128 = ["merchant", "operator", "platform"]
            .iter()
            .map(|k| split[k].as_str().unwrap().parse::<u128>().unwrap())
            .sum();
        assert_eq!(sum.to_string(), split["gross"].as_str().unwrap());
    }
}
