//! Card on-ramp HTTP handlers (feature `card-onramp`, off by
//! default).
//!
//! Wiring for the merged provider boundary in
//! `crate::card_onramp` (PR 211). Rules kept from the boundary:
//! - Card data never enters this node: session requests carry
//!   only an id, an amount and a currency; the provider's hosted
//!   page collects the card.
//! - The environment is sandbox or testnet only, because
//!   `Environment::parse` rejects live/prod/mainnet names and
//!   `ProviderConfig::build` rejects placeholder secrets.
//! - Config, session-create and session-read are Casbin-gated
//!   (`crate::rbac`, resource `card_onramp`) in the tenant
//!   domain, so only root / `operator_admin` policies pass.
//! - The webhook route is called by the provider, not by a
//!   session: it is gated by the HMAC signature check in
//!   `ProviderConfig::verify_webhook_signature` over the raw
//!   body, and fails closed (503) while no validated config is
//!   stored. An unverified payload never reaches
//!   `apply_webhook_event`.
//! - Secrets are accepted only in the config request, are held
//!   only inside the built `ProviderConfig`, and are never
//!   returned or logged.

use std::sync::Arc;

use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};

use super::session::{err, require_auth};
use super::NodeState;
use crate::auth::SessionClaims;
use crate::card_onramp::{Environment, OnrampError, ProviderConfig, Session, WebhookEvent};
use crate::rbac::{authorize_tenant, Action, Resource};

pub(super) fn mount_card_onramp_routes(
    router: axum::Router<Arc<NodeState>>,
) -> axum::Router<Arc<NodeState>> {
    router
        .route(
            "/api/card-onramp/config",
            axum::routing::post(configure_provider),
        )
        .route(
            "/api/card-onramp/sessions",
            axum::routing::post(create_session),
        )
        .route(
            "/api/card-onramp/sessions/{id}",
            axum::routing::get(get_session),
        )
        .route(
            "/api/card-onramp/webhook",
            axum::routing::post(receive_webhook),
        )
}

async fn gate(
    state: &NodeState,
    claims: &SessionClaims,
    action: Action,
) -> Result<(), (StatusCode, Json<Value>)> {
    if authorize_tenant(&state.db, claims, Resource::CardOnramp, action).await {
        Ok(())
    } else {
        Err(err(StatusCode::FORBIDDEN, "insufficient role"))
    }
}

/// Result of a card on-ramp handler returning a JSON body.
type JsonResult = Result<Json<Value>, (StatusCode, Json<Value>)>;

/// Result of a card on-ramp handler returning a status
/// plus a JSON body.
type CreatedResult = Result<(StatusCode, Json<Value>), (StatusCode, Json<Value>)>;

/// The Casbin action a card on-ramp handler needs, as a
/// type parameter for the `Authed` extractor below.
trait GateAction {
    const ACTION: Action;
}

/// Marker for handlers that read the on-ramp state.
struct ReadGate;
impl GateAction for ReadGate {
    const ACTION: Action = Action::Read;
}

/// Marker for handlers that create on-ramp state.
struct CreateGate;
impl GateAction for CreateGate {
    const ACTION: Action = Action::Create;
}

/// Session claims for a card on-ramp handler, extracted by
/// running this module's auth + Casbin gate prologue once
/// (packet N-D1 dedup; the fiat routes use the same shape
/// through their own extractors in `super::fiat`). The
/// rejection is the prologue's own error value, so
/// unauthenticated and insufficient-role answers keep
/// their exact status and body.
struct Authed<G> {
    claims: SessionClaims,
    gate: std::marker::PhantomData<G>,
}

impl<G> axum::extract::FromRequestParts<Arc<NodeState>> for Authed<G>
where
    G: GateAction + Send + Sync,
{
    type Rejection = (StatusCode, Json<Value>);

    async fn from_request_parts(
        parts: &mut axum::http::request::Parts,
        state: &Arc<NodeState>,
    ) -> Result<Self, Self::Rejection> {
        let claims = require_auth(state, &parts.headers).await?;
        gate(state, &claims, G::ACTION).await?;
        Ok(Self {
            claims,
            gate: std::marker::PhantomData,
        })
    }
}

fn store(
    state: &NodeState,
) -> Result<std::sync::MutexGuard<'_, crate::card_onramp::OnrampStore>, (StatusCode, Json<Value>)> {
    state.card_onramp.lock().map_err(|_| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            "card on-ramp store unavailable",
        )
    })
}

fn onramp_error(error: &OnrampError) -> (StatusCode, Json<Value>) {
    let status = match error {
        OnrampError::UnusableSecret(_)
        | OnrampError::SecretsMustDiffer
        | OnrampError::InvalidProviderUrl
        | OnrampError::MissingProviderId
        | OnrampError::UnknownEnvironment(_)
        | OnrampError::UnknownEventType(_)
        | OnrampError::InvalidSession => StatusCode::BAD_REQUEST,
        OnrampError::SessionNotFound(_) => StatusCode::NOT_FOUND,
        OnrampError::DuplicateSession(_)
        | OnrampError::SessionAlreadyTerminal
        | OnrampError::InvalidTransition => StatusCode::CONFLICT,
        OnrampError::EventSessionMismatch => StatusCode::UNPROCESSABLE_ENTITY,
    };
    err(status, error.to_string())
}

fn session_json(id: &str, session: &Session) -> Value {
    json!({
        "id": id,
        "amountCents": session.amount_cents,
        "currency": session.currency,
        "status": session.status.as_str(),
    })
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct ConfigBody {
    provider_id: String,
    environment: String,
    provider_base_url: String,
    webhook_secret: String,
    api_key: String,
}

/// Configure the sandbox/testnet provider. The secrets in this
/// request are validated by `ProviderConfig::build` and are
/// never echoed back: the response carries only the provider
/// id, environment and base URL.
pub(super) async fn configure_provider(
    State(state): State<Arc<NodeState>>,
    Authed {
        claims: _claims, ..
    }: Authed<CreateGate>,
    Json(body): Json<ConfigBody>,
) -> JsonResult {
    let environment = Environment::parse(&body.environment).map_err(|e| onramp_error(&e))?;
    let config = ProviderConfig::build(
        &body.provider_id,
        &body.webhook_secret,
        &body.api_key,
        &body.provider_base_url,
        environment,
    )
    .map_err(|e| onramp_error(&e))?;
    let response = json!({
        "providerId": config.provider_id(),
        "environment": config.environment().as_str(),
        "providerBaseUrl": config.provider_base_url(),
        "configured": true,
    });
    store(&state)?.configure(config);
    Ok(Json(response))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct CreateSessionBody {
    id: String,
    amount_cents: i64,
    currency: String,
}

/// Create a pending session. Refuses with 503 while no
/// validated provider config is stored: a session without a
/// configured sandbox/testnet provider would be fake success.
pub(super) async fn create_session(
    State(state): State<Arc<NodeState>>,
    Authed {
        claims: _claims, ..
    }: Authed<CreateGate>,
    Json(body): Json<CreateSessionBody>,
) -> CreatedResult {
    let mut guard = store(&state)?;
    if guard.config().is_none() {
        return Err(err(
            StatusCode::SERVICE_UNAVAILABLE,
            "card on-ramp provider is not configured",
        ));
    }
    let session = guard
        .create_session(&body.id, body.amount_cents, &body.currency)
        .map_err(|e| onramp_error(&e))?;
    Ok((StatusCode::CREATED, Json(session_json(&body.id, &session))))
}

pub(super) async fn get_session(
    State(state): State<Arc<NodeState>>,
    Authed {
        claims: _claims, ..
    }: Authed<ReadGate>,
    Path(id): Path<String>,
) -> JsonResult {
    let session = store(&state)?.session(&id).map_err(|e| onramp_error(&e))?;
    Ok(Json(session_json(&id, &session)))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct WebhookBody {
    session_id: String,
    event_type: String,
    amount_cents: i64,
    currency: String,
}

/// Provider webhook. The `x-onramp-signature` header must be
/// the hex HMAC-SHA256 of the raw body under the configured
/// webhook secret; verification runs on the raw bytes before
/// any JSON parsing or state change.
pub(super) async fn receive_webhook(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let signature = headers
        .get("x-onramp-signature")
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .to_string();
    let mut guard = store(&state)?;
    let Some(config) = guard.config() else {
        return Err(err(
            StatusCode::SERVICE_UNAVAILABLE,
            "card on-ramp provider is not configured",
        ));
    };
    if !config.verify_webhook_signature(&body, &signature) {
        return Err(err(StatusCode::UNAUTHORIZED, "invalid webhook signature"));
    }
    let parsed: WebhookBody = serde_json::from_slice(&body)
        .map_err(|_| err(StatusCode::BAD_REQUEST, "invalid webhook payload"))?;
    let event = WebhookEvent {
        event_type: parsed.event_type,
        amount_cents: parsed.amount_cents,
        currency: parsed.currency,
    };
    let status = guard
        .apply_event(&parsed.session_id, &event)
        .map_err(|e| onramp_error(&e))?;
    Ok(Json(
        json!({ "id": parsed.session_id, "status": status.as_str() }),
    ))
}
