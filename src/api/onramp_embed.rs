//! Embedded card on-ramp HTTP handlers (feature `onramp-embed`,
//! off by default).
//!
//! Routes:
//! - `POST /api/checkout/unified/{id}/card-session` — public,
//!   like the other checkout actions: the checkout id is the
//!   capability. Creates (or returns) the card session for the
//!   checkout and hands back the provider widget URL to embed.
//! - `POST /api/onramp/webhook/{provider}` — the provider's
//!   server-to-server delivery. Verified when the delivery
//!   carries a checkable signature; when it does not, the order
//!   is read back from the provider over the authenticated API
//!   before anything is applied (Transak's own guidance: confirm
//!   an order's status via Get Order). Either way the webhook
//!   only records the provider's CLAIM — the watcher confirms
//!   delivery on chain.
//! - `GET /api/projects/{projectId}/onramp/sessions/{sessionId}`
//!   — the merchant's own view (project domain, `CardOnramp`).
//! - `GET /api/onramp/sessions/{sessionId}` — the operator's
//!   view (tenant domain, `CardOnramp`).
//!
//! When no provider is configured the routes answer 503 with
//! the reason; the rest of the node is unaffected.

use std::sync::Arc;

use axum::{
    body::Bytes,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    Json,
};
use rust_decimal::Decimal;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use time::OffsetDateTime;
use uuid::Uuid;

use super::session::{err, require_auth};
use super::NodeState;
use crate::db::{NewOnrampSession, OnrampSessionRecord, OnrampWebhookOutcome};
use crate::onramp_embed::{
    asset_for_chain, crypto_amount_to_minor, CreateSessionRequest, FeeBearer, ProviderOrder,
};
use crate::rbac::{authorize_project_merchant_only, authorize_tenant, Action, Resource};
use crate::wallet_registry::{ChainKind, WalletRegistryView, WalletStatus};

pub(super) fn mount_onramp_embed_routes(
    router: axum::Router<Arc<NodeState>>,
) -> axum::Router<Arc<NodeState>> {
    router
        .route(
            "/api/checkout/unified/{id}/card-session",
            axum::routing::post(create_card_session),
        )
        .route(
            "/api/onramp/webhook/{provider}",
            axum::routing::post(onramp_webhook),
        )
        .route(
            "/api/projects/{projectId}/onramp/sessions/{sessionId}",
            axum::routing::get(get_project_session),
        )
        .route(
            "/api/onramp/sessions/{sessionId}",
            axum::routing::get(get_operator_session),
        )
}

fn db_err(error: sqlx::Error) -> (StatusCode, Json<Value>) {
    err(
        StatusCode::INTERNAL_SERVER_ERROR,
        format!("database error: {error}"),
    )
}

fn session_json(record: &OnrampSessionRecord) -> Value {
    json!({
        "id": record.id,
        "unifiedCheckoutId": record.unified_checkout_id,
        "paymentId": record.payment_id,
        "projectId": record.project_id,
        "provider": record.provider,
        "providerOrderId": record.provider_order_id,
        "destinationAddress": record.destination_address,
        "chainId": record.chain_id,
        "tokenAddress": record.token_address,
        "asset": record.asset,
        "fiatCurrency": record.fiat_currency,
        "fiatAmountMinor": record.fiat_amount_minor,
        "expectedCryptoMinor": record.expected_crypto_minor,
        "deliveredCryptoMinor": record.delivered_crypto_minor,
        "providerClaimedMinor": record.provider_claimed_minor,
        "claimMismatch": record.claim_mismatch,
        "feeBearer": record.fee_bearer,
        "status": record.status,
        "arrivalTxHash": record.arrival_tx_hash,
        "arrivalConfirmed": record.arrival_confirmed,
        "settledUnarrived": record.settled_unarrived,
        "reorgAfterClose": record.reorg_after_close,
        "excessMinor": record.excess_minor,
        "shortfallMinor": record.shortfall_minor,
        "expiresAt": record.expires_at.to_string(),
        "createdAt": record.created_at.to_string(),
    })
}

/// The provider fee is never hidden inside our fee: the checkout
/// shows it as its own line, charged by the provider inside the
/// widget before the payer confirms.
fn fee_note(bearer: FeeBearer) -> &'static str {
    match bearer {
        FeeBearer::Payer => {
            "The card provider's fee is added on top of the invoice amount and is shown by the provider before you confirm the payment."
        }
        FeeBearer::Merchant => {
            "The card provider's fee is taken out of the delivered amount by the provider and is shown by the provider before you confirm the payment."
        }
    }
}

async fn create_card_session(
    State(state): State<Arc<NodeState>>,
    Path(id): Path<Uuid>,
) -> Result<(StatusCode, Json<Value>), (StatusCode, Json<Value>)> {
    let Some(provider) = state.onramp.provider.clone() else {
        return Err(err(
            StatusCode::SERVICE_UNAVAILABLE,
            format!(
                "card on-ramp is not configured: {}",
                state
                    .onramp
                    .unconfigured_reason
                    .clone()
                    .unwrap_or_else(|| "no provider configured".to_string())
            ),
        ));
    };
    let checkout = state
        .db
        .get_unified_checkout(id)
        .await
        .map_err(db_err)?
        .ok_or_else(|| {
            err(
                StatusCode::NOT_FOUND,
                "unified checkout not found".to_string(),
            )
        })?;
    if checkout.status != "open" {
        return Err(err(
            StatusCode::CONFLICT,
            "checkout is already closed".to_string(),
        ));
    }
    let payment = state
        .db
        .get_public_checkout(checkout.payment_id)
        .await
        .map_err(db_err)?
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "payment not found".to_string()))?;
    let chain_id = u64::try_from(payment.chain_id).unwrap_or_default();
    let Some((symbol, network, _decimals)) = asset_for_chain(chain_id) else {
        return Err(err(
            StatusCode::UNPROCESSABLE_ENTITY,
            "the card rail supports USDC on Base and USDT on BSC only".to_string(),
        ));
    };
    if payment.token_symbol != symbol {
        return Err(err(
            StatusCode::UNPROCESSABLE_ENTITY,
            "payment asset is not supported by the card rail".to_string(),
        ));
    }
    let invoice = state
        .db
        .get_fiat_invoice(checkout.fiat_invoice_id)
        .await
        .map_err(db_err)?
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "fiat invoice not found".to_string()))?;

    // The destination is the merchant's main contract wallet for
    // this chain, from the wallet registry — never an address
    // supplied by the payer or the request.
    let chain_kind = if chain_id == 8453 {
        ChainKind::Base
    } else {
        ChainKind::Bsc
    };
    let wallet_address = {
        let registry = state.wallet_registry.lock().map_err(|_| {
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                "wallet registry lock".to_string(),
            )
        })?;
        let entry = registry
            .main_wallet(Some(&checkout.project_id.to_string()), chain_kind)
            .ok_or_else(|| {
                err(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "merchant has no main contract wallet registered for this chain".to_string(),
                )
            })?;
        if entry.status != WalletStatus::Active || entry.currency != symbol {
            return Err(err(
                StatusCode::UNPROCESSABLE_ENTITY,
                "merchant contract wallet is not active for this asset".to_string(),
            ));
        }
        entry.identifier.clone()
    };

    let expected_minor: u128 = payment.expected_amount.trim().parse().map_err(|_| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            "payment expected amount is not a number".to_string(),
        )
    })?;
    let outcome = state
        .db
        .create_onramp_session(&NewOnrampSession {
            unified_checkout_id: checkout.id,
            payment_id: payment.id,
            project_id: checkout.project_id,
            tenant_id: checkout.tenant_id,
            provider: provider.provider_id().to_string(),
            destination_address: wallet_address.clone(),
            chain_id: payment.chain_id,
            token_address: payment.token_address.clone(),
            asset: symbol.to_string(),
            fiat_currency: invoice.currency.clone(),
            fiat_amount_minor: invoice.amount_fiat_minor,
            expected_crypto_minor: expected_minor.to_string(),
            fee_bearer: state.onramp.fee_bearer.as_str().to_string(),
            expires_at: payment.expires_at,
        })
        .await
        .map_err(db_err)?;
    let record = outcome.record;

    // Hand back the stored widget URL while it is still live;
    // mint a fresh one only when there is none or it expired.
    let widget_live = match (record.widget_url.clone(), record.widget_expires_at) {
        (Some(url), Some(expires)) if expires > OffsetDateTime::now_utc() => Some(url),
        _ => None,
    };
    let (widget_url, widget_expires_at) = match widget_live {
        Some(url) => (url, record.widget_expires_at),
        None => {
            let created = provider
                .create_session(&CreateSessionRequest {
                    partner_order_id: record.id.to_string(),
                    wallet_address,
                    asset: symbol.to_string(),
                    network: network.to_string(),
                    chain_id,
                    fiat_currency: invoice.currency.clone(),
                    fiat_amount: Decimal::new(invoice.amount_fiat_minor, 2),
                    fee_bearer: state.onramp.fee_bearer,
                })
                .await
                .map_err(|error| {
                    err(
                        StatusCode::BAD_GATEWAY,
                        format!("provider session failed: {error}"),
                    )
                })?;
            let expires = OffsetDateTime::from_unix_timestamp(created.expires_at_unix)
                .unwrap_or_else(|_| OffsetDateTime::now_utc());
            state
                .db
                .set_onramp_widget(record.id, &created.widget_url, expires)
                .await
                .map_err(db_err)?;
            (created.widget_url, Some(expires))
        }
    };

    let status = if outcome.created {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok((
        status,
        Json(json!({
            "session": session_json(&record),
            "provider": provider.provider_id(),
            "widgetUrl": widget_url,
            "widgetExpiresAt": widget_expires_at.map(|t| t.to_string()),
            "feeBearer": state.onramp.fee_bearer.as_str(),
            "providerFeeNote": fee_note(state.onramp.fee_bearer),
        })),
    ))
}

async fn onramp_webhook(
    State(state): State<Arc<NodeState>>,
    Path(provider_name): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<(StatusCode, Json<Value>), (StatusCode, Json<Value>)> {
    let Some(provider) = state.onramp.provider.clone() else {
        return Err(err(
            StatusCode::SERVICE_UNAVAILABLE,
            "card on-ramp is not configured".to_string(),
        ));
    };
    if provider_name != provider.provider_id() {
        return Err(err(
            StatusCode::NOT_FOUND,
            "unknown on-ramp provider".to_string(),
        ));
    }
    let signature = headers
        .get("x-transak-signature")
        .and_then(|value| value.to_str().ok());
    let verified = provider.verify_provider_webhook(&body, signature);
    // The partner order id is only a lookup key until the event
    // is verified or confirmed against the provider's API.
    let parsed = provider.parse_webhook(&body);
    let order: ProviderOrder = if verified {
        parsed.map_err(|error| {
            err(
                StatusCode::BAD_REQUEST,
                format!("webhook payload did not parse: {error}"),
            )
        })?
    } else {
        let partner_order_id = parsed
            .as_ref()
            .map(|order| order.partner_order_id.clone())
            .unwrap_or_default();
        if partner_order_id.is_empty() {
            return Err(err(
                StatusCode::UNAUTHORIZED,
                "webhook signature could not be verified".to_string(),
            ));
        }
        // Unverifiable delivery: trust nothing in the body. Read
        // the order back over the authenticated provider API and
        // apply THAT.
        provider
            .session_status(&partner_order_id)
            .await
            .map_err(|error| {
                err(
                    StatusCode::BAD_GATEWAY,
                    format!("provider status read failed: {error}"),
                )
            })?
    };
    let partner_order_id: Uuid = order.partner_order_id.parse().map_err(|_| {
        err(
            StatusCode::BAD_REQUEST,
            "webhook carried no valid partner order id".to_string(),
        )
    })?;
    let claimed_minor = match state.db.get_onramp_session(partner_order_id).await {
        Ok(Some(session)) => {
            let decimals = asset_for_chain(u64::try_from(session.chain_id).unwrap_or_default())
                .map(|(_, _, decimals)| decimals)
                .unwrap_or(6);
            order
                .delivered_amount
                .and_then(|amount| crypto_amount_to_minor(amount, decimals))
        }
        _ => None,
    };
    let payload_hash = hex::encode(Sha256::digest(&body));
    let outcome = state
        .db
        .apply_onramp_webhook(
            partner_order_id,
            provider.provider_id(),
            &payload_hash,
            &order,
            claimed_minor,
        )
        .await
        .map_err(db_err)?;
    match outcome {
        OnrampWebhookOutcome::Applied(status) => Ok((
            StatusCode::OK,
            Json(
                json!({ "outcome": "applied", "sessionStatus": status.as_str(), "verified": verified }),
            ),
        )),
        OnrampWebhookOutcome::Duplicate => {
            Ok((StatusCode::OK, Json(json!({ "outcome": "duplicate" }))))
        }
        OnrampWebhookOutcome::NotFound => Err(err(
            StatusCode::NOT_FOUND,
            "no on-ramp session for this partner order id".to_string(),
        )),
        OnrampWebhookOutcome::Terminal => Ok((
            StatusCode::OK,
            Json(json!({ "outcome": "ignored_terminal" })),
        )),
    }
}

async fn get_project_session(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path((project_id, session_id)): Path<(Uuid, Uuid)>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    if !authorize_project_merchant_only(
        &state.db,
        &claims,
        Resource::CardOnramp,
        Action::Read,
        project_id,
    )
    .await
    {
        return Err(err(
            StatusCode::FORBIDDEN,
            "merchant scope only".to_string(),
        ));
    }
    let session = state
        .db
        .get_onramp_session(session_id)
        .await
        .map_err(db_err)?
        .filter(|session| session.project_id == project_id)
        .ok_or_else(|| {
            err(
                StatusCode::NOT_FOUND,
                "on-ramp session not found".to_string(),
            )
        })?;
    Ok(Json(session_json(&session)))
}

async fn get_operator_session(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(session_id): Path<Uuid>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    if !authorize_tenant(&state.db, &claims, Resource::CardOnramp, Action::Read).await {
        return Err(err(
            StatusCode::FORBIDDEN,
            "operator scope only".to_string(),
        ));
    }
    let session = state
        .db
        .get_onramp_session(session_id)
        .await
        .map_err(db_err)?
        .ok_or_else(|| {
            err(
                StatusCode::NOT_FOUND,
                "on-ramp session not found".to_string(),
            )
        })?;
    Ok(Json(session_json(&session)))
}
