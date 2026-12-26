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

use super::{err, require_auth, resolve_chain_token, NodeState};

pub(super) async fn list_payments(
    State(state): State<Arc<NodeState>>,
    headers: axum::http::HeaderMap,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    let list = state
        .db
        .list_payments(claims.tenant_id, 100)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(json!({ "payments": list })))
}

pub(super) async fn public_checkout(
    State(state): State<Arc<NodeState>>,
    Path(payment_id): Path<Uuid>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let payment = state
        .db
        .get_public_checkout(payment_id)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "payment not found"))?;
    if payment.chain_id <= 0 {
        return Err(err(StatusCode::BAD_REQUEST, "invalid payment chain id"));
    }
    let (allowed_token, _, _) = resolve_chain_token(&state, payment.chain_id as u64)?;
    crate::qr::validate_qr_chain_token(&payment, &allowed_token)
        .map_err(|msg| err(StatusCode::BAD_REQUEST, msg))?;
    Ok(Json(json!({ "payment": payment })))
}

#[derive(Deserialize)]
pub(crate) struct QrQuery {
    #[serde(default)]
    mode: Option<String>,
}

pub(super) async fn public_checkout_qr_svg(
    State(state): State<Arc<NodeState>>,
    Path(payment_id): Path<Uuid>,
    axum::extract::Query(q): axum::extract::Query<QrQuery>,
) -> Result<Response, (StatusCode, Json<Value>)> {
    let payment = state
        .db
        .get_public_checkout(payment_id)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "payment not found"))?;
    if payment.chain_id <= 0 {
        return Err(err(StatusCode::BAD_REQUEST, "invalid payment chain id"));
    }
    let (allowed_token, _, _) = resolve_chain_token(&state, payment.chain_id as u64)
        .map_err(|(status, json)| (status, json))?;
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
