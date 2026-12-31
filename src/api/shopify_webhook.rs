//! Shopify order webhook bridge (feature `shopify`, off by
//! default). Split from `api/shopify.rs` for the file-size
//! ratchet; the rules are unchanged: the shared-secret HMAC over
//! the raw body is verified before anything is parsed or stored,
//! a paid order for a linked shop creates exactly one invoice
//! through the existing invoice path, and every outcome is
//! recorded in `shopify_order_links`.

use std::sync::Arc;

use axum::{
    extract::State,
    http::{HeaderMap, StatusCode},
    Json,
};
use serde_json::{json, Value};

use super::session::err;
use super::shopify::app_settings;
use super::NodeState;
use crate::shopify::{
    order_to_invoice_draft, validate_shop_domain, verify_shopify_webhook, ShopifyOrderWebhook,
};

/// Record one bridge outcome on a claimed link row and shape the
/// webhook response. Permanent outcomes answer 200 (a retry
/// cannot change them); transient ones answer 503 so Shopify
/// retries the delivery later.
async fn finish_link(
    state: &NodeState,
    link_id: uuid::Uuid,
    status: &str,
    payment_id: Option<uuid::Uuid>,
    detail: Option<String>,
) -> (StatusCode, Json<Value>) {
    if let Err(e) = state
        .db
        .finish_shopify_order_link(link_id, status, payment_id, detail.as_deref())
        .await
    {
        return err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
    }
    let code = if status == "failed_transient" {
        StatusCode::SERVICE_UNAVAILABLE
    } else {
        StatusCode::OK
    };
    (
        code,
        Json(json!({ "recorded": status, "paymentId": payment_id })),
    )
}

/// The order-to-invoice bridge. Shopify calls this route; the
/// shared secret HMAC over the raw body is the only credential,
/// verified before anything is parsed or stored. A paid order
/// for a linked shop creates exactly one invoice through the
/// existing invoice path (`create_payment_inner`, shared core
/// fee math) — the bridge adds no fee or invoice logic of its
/// own. Every outcome is recorded in `shopify_order_links`.
pub(super) async fn receive_webhook(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> (StatusCode, Json<Value>) {
    let settings = match app_settings(&state) {
        Ok(settings) => settings,
        Err(e) => return e,
    };
    let header = |name: &str| {
        headers
            .get(name)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string)
    };
    let (Some(shop_raw), Some(signature), Some(topic)) = (
        header("x-shopify-shop-domain"),
        header("x-shopify-hmac-sha256"),
        header("x-shopify-topic"),
    ) else {
        return err(
            StatusCode::BAD_REQUEST,
            "shopify webhook headers are missing",
        );
    };
    let Some(shop_domain) = validate_shop_domain(&shop_raw) else {
        return err(StatusCode::BAD_REQUEST, "invalid shop domain");
    };
    if !verify_shopify_webhook(&settings.client_secret, &body, &signature) {
        return err(
            StatusCode::UNAUTHORIZED,
            "shopify webhook signature check failed",
        );
    }
    let shop = match state.db.get_shopify_shop_by_domain(&shop_domain).await {
        Ok(Some(shop)) => shop,
        Ok(None) => {
            return err(StatusCode::NOT_FOUND, "shop is not registered on this node");
        }
        Err(e) => return err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    };
    if topic != "orders/create" && topic != "orders/paid" {
        return (
            StatusCode::OK,
            Json(json!({ "ignored": "topic", "topic": topic })),
        );
    }
    let order: ShopifyOrderWebhook = match serde_json::from_slice(&body) {
        Ok(order) => order,
        Err(_) => {
            return err(
                StatusCode::BAD_REQUEST,
                "shopify order payload is malformed",
            );
        }
    };
    let order_id = i64::try_from(order.id).unwrap_or(i64::MAX);
    // Claim the order before any invoice work: a duplicate
    // delivery finds the recorded outcome and never creates twice.
    let link = match state
        .db
        .claim_shopify_order_link(shop.tenant_id, &shop_domain, order_id)
        .await
    {
        Ok(Some(link)) => link,
        Ok(None) => {
            return match state
                .db
                .get_shopify_order_link(&shop_domain, order_id)
                .await
            {
                Ok(Some(existing)) => (
                    StatusCode::OK,
                    Json(json!({
                        "recorded": existing.status,
                        "paymentId": existing.payment_id,
                        "duplicate": true,
                    })),
                ),
                Ok(None) => err(StatusCode::CONFLICT, "order outcome is being recorded"),
                Err(e) => err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
            };
        }
        Err(e) => return err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    };
    let draft = match order_to_invoice_draft(&order) {
        Ok(draft) => draft,
        Err(e) => {
            return finish_link(
                &state,
                link.id,
                "invalid_payload",
                None,
                Some(e.to_string()),
            )
            .await;
        }
    };
    if !draft.shopify_reported_paid {
        return finish_link(&state, link.id, "awaiting_payment", None, None).await;
    }
    let (Some(project_id), Some(chain_id)) = (shop.project_id, shop.chain_id) else {
        return finish_link(
            &state,
            link.id,
            "unlinked",
            None,
            Some("shop is not linked to a project".to_string()),
        )
        .await;
    };
    let project = match state.db.get_project(shop.tenant_id, project_id).await {
        Ok(Some(project)) => project,
        Ok(None) => {
            return finish_link(
                &state,
                link.id,
                "rejected",
                None,
                Some("linked project no longer exists".to_string()),
            )
            .await;
        }
        Err(e) => return err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    };
    let chain_u64 = u64::try_from(chain_id).unwrap_or(0);
    let (_token_addr, token_symbol, token_decimals) =
        match super::session::resolve_chain_token(&state, chain_u64) {
            Ok(token) => token,
            Err(e) => return e,
        };
    // The bridge settles in the chain's USD stablecoin, so only
    // USD orders map, at the token's own decimals. There is no FX
    // path in this node (FX is parked), so other currencies are
    // recorded, never converted with an invented rate.
    if draft.currency != "USD" || !matches!(token_symbol, "USDC" | "USDT") || token_decimals < 2 {
        return finish_link(
            &state,
            link.id,
            "unsupported_currency",
            None,
            Some(format!(
                "order currency {} cannot settle in {token_symbol}",
                draft.currency
            )),
        )
        .await;
    }
    let scale = 10u128.pow(u32::from(token_decimals - 2));
    let amount_minor = match u128::try_from(draft.amount_minor) {
        Ok(value) => value,
        Err(_) => {
            return err(
                StatusCode::BAD_REQUEST,
                "negative Shopify order amount cannot be invoiced",
            );
        }
    };
    let base_amount = amount_minor * scale;
    let order_ref = format!("shopify:{}", draft.external_order_id);
    match super::merchant::create_payment_inner(
        &state,
        shop.tenant_id,
        project,
        chain_u64,
        &order_ref,
        &base_amount.to_string(),
        60,
    )
    .await
    {
        Ok(value) => {
            let payment_id = value
                .pointer("/payment/id")
                .and_then(Value::as_str)
                .and_then(|raw| raw.parse::<uuid::Uuid>().ok());
            finish_link(&state, link.id, "invoice_created", payment_id, None).await
        }
        Err((status, _)) if status == StatusCode::SERVICE_UNAVAILABLE => {
            finish_link(
                &state,
                link.id,
                "failed_transient",
                None,
                Some("invoice creation is paused; delivery will be retried".to_string()),
            )
            .await
        }
        Err((status, body)) => {
            let detail = body
                .get("error")
                .and_then(Value::as_str)
                .unwrap_or("invoice creation refused")
                .to_string();
            finish_link(
                &state,
                link.id,
                "rejected",
                None,
                Some(format!("{status}: {detail}")),
            )
            .await
        }
    }
}
