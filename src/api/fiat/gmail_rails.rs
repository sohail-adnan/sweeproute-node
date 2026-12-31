//! Gmail bank-alert channel HTTP handlers (feature
//! `fiat-gmail`): OAuth connect, callback, connection status
//! and disconnect, in the operator scope and in each
//! merchant's project scope. The design rules live in
//! `crate::fiat_gmail`.
//!
//! Rules kept from the design:
//! - The merchant connects his own mailbox inside his own
//!   project scope only (Casbin project domain, resource
//!   `fiat`, the same family as his rail accounts). The
//!   operator connects his own mailbox in the tenant scope
//!   and gets read-only oversight of his merchants'
//!   connections: health fields only, never token references,
//!   never alert contents.
//! - Token values go straight from the token grant to the
//!   secret provider. Responses carry no token value, no
//!   secret reference and no fingerprint.
//! - The callback is bound by the single-use state nonce
//!   (consumed exactly once, ten-minute life, PKCE verifier
//!   bound to the same row), never by a session: Google
//!   redirects the merchant's browser here.

use std::sync::Arc;

use axum::{
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::Redirect,
    Json,
};
use secrecy::{ExposeSecret, SecretString};
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

use super::super::session::{err, require_auth};
use super::super::NodeState;
use super::{gate, gate_project};
use crate::auth::SessionClaims;
use crate::db::GmailConnectionRecord;
use crate::fiat_gmail::client::GmailClient;
use crate::fiat_gmail::oauth::GoogleOAuth;
use crate::rbac::Action;
use crate::secrets::SecretRef;

pub(super) fn mount_gmail_routes(
    router: axum::Router<Arc<NodeState>>,
) -> axum::Router<Arc<NodeState>> {
    router
        .route(
            "/api/fiat/gmail/connect",
            axum::routing::post(connect_operator),
        )
        .route(
            "/api/fiat/gmail/connection",
            axum::routing::get(operator_connection),
        )
        .route(
            "/api/fiat/gmail/disconnect",
            axum::routing::post(disconnect_operator),
        )
        .route(
            "/api/fiat/gmail/connections",
            axum::routing::get(list_connections),
        )
        .route(
            "/api/fiat/gmail/allowlist",
            axum::routing::put(update_allowlist_operator),
        )
        .route(
            "/api/projects/{projectId}/fiat/gmail/allowlist",
            axum::routing::put(update_allowlist_merchant),
        )
        .route(
            "/api/projects/{projectId}/fiat/gmail/connect",
            axum::routing::post(connect_merchant),
        )
        .route(
            "/api/projects/{projectId}/fiat/gmail/connection",
            axum::routing::get(merchant_connection),
        )
        .route(
            "/api/projects/{projectId}/fiat/gmail/disconnect",
            axum::routing::post(disconnect_merchant),
        )
        .route(
            "/api/fiat/gmail/callback",
            axum::routing::get(oauth_callback),
        )
}

/// The operator's Gmail app settings, with the client secret
/// resolved from the secret provider. The secret value never
/// leaves this module's grant calls.
struct GmailSettings {
    client_id: String,
    client_secret: String,
    redirect_uri: String,
    api_base: String,
    token_base_url: Option<String>,
}

fn configured_app(
    state: &NodeState,
) -> Result<&crate::fiat_gmail::GmailAppConfig, (StatusCode, Json<Value>)> {
    match state.gmail.as_ref() {
        Some(app) => Ok(app),
        None => Err(err(
            StatusCode::SERVICE_UNAVAILABLE,
            "gmail alerts are not configured on this node",
        )),
    }
}

/// Resolve one secret value by its stored reference. The
/// value is returned to this module's grant calls only.
fn resolve_secret_value(
    state: &NodeState,
    reference_text: &str,
    label: &str,
) -> Result<String, (StatusCode, Json<Value>)> {
    let reference = SecretRef::parse(reference_text).map_err(|_| {
        err(
            StatusCode::SERVICE_UNAVAILABLE,
            format!("{label} reference is invalid"),
        )
    })?;
    state
        .secrets
        .get(&reference)
        .map(|value| value.expose_secret().to_string())
        .map_err(|_| {
            err(
                StatusCode::SERVICE_UNAVAILABLE,
                format!("{label} is unavailable"),
            )
        })
}

fn app_settings(state: &NodeState) -> Result<GmailSettings, (StatusCode, Json<Value>)> {
    let app = configured_app(state)?;
    let client_secret = resolve_secret_value(state, &app.client_secret_ref, "gmail client secret")?;
    Ok(GmailSettings {
        client_id: app.client_id.clone(),
        client_secret,
        redirect_uri: app.redirect_uri.clone(),
        api_base: app.api_base().to_string(),
        token_base_url: app.token_base_url.clone(),
    })
}

fn adapter(settings: &GmailSettings) -> Result<GoogleOAuth, (StatusCode, Json<Value>)> {
    GoogleOAuth::new(
        &settings.client_id,
        &settings.client_secret,
        &settings.redirect_uri,
        settings.token_base_url.as_deref(),
    )
    .map_err(|e| err(StatusCode::SERVICE_UNAVAILABLE, e.to_string()))
}

fn db_err(error: sqlx::Error) -> (StatusCode, Json<Value>) {
    err(StatusCode::INTERNAL_SERVER_ERROR, error.to_string())
}

/// The public connection shape. Token values, secret
/// references and fingerprints are never included; the
/// allowlist and health fields are the merchant's own
/// configuration, safe to show him and to the operator's
/// oversight.
fn connection_json(connection: &GmailConnectionRecord) -> Value {
    json!({
        "id": connection.id,
        "projectId": connection.project_id,
        "accountScope": if connection.project_id.is_some() { "merchant" } else { "operator" },
        "emailAddress": connection.email_address,
        "status": connection.status,
        "connected": connection.status == "connected",
        "allowlist": connection.allowlist,
        "tokenExpiresAt": connection.token_expires_at.map(|t| t.unix_timestamp()),
        "lastPolledAt": connection.last_polled_at.map(|t| t.to_string()),
        "lastError": connection.last_error,
        "createdAt": connection.created_at.to_string(),
    })
}

// ------------------------------------------------------------------
// Connect: bind a single-use state nonce, hand back Google's
// consent URL.
// ------------------------------------------------------------------

async fn connect_in_scope(
    state: &NodeState,
    claims: &SessionClaims,
    project_scope: Option<Uuid>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let settings = app_settings(state)?;
    let oauth = adapter(&settings)?;
    let nonce = crate::auth::random_hex(32);
    let (authorize_url, verifier) = oauth.authorize_url(&nonce);
    state
        .db
        .create_gmail_oauth_state(
            &nonce,
            claims.tenant_id,
            project_scope,
            &claims.email,
            verifier.secret(),
            600,
        )
        .await
        .map_err(db_err)?;
    Ok(Json(json!({ "authorizeUrl": authorize_url })))
}

pub(super) async fn connect_operator(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Create).await?;
    connect_in_scope(&state, &claims, None).await
}

pub(super) async fn connect_merchant(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(project_id): Path<Uuid>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate_project(&state, &claims, Action::Create, project_id).await?;
    connect_in_scope(&state, &claims, Some(project_id)).await
}

// ------------------------------------------------------------------
// Callback: consume the nonce once, exchange the code, store
// the tokens in the secret provider, record the connection.
// ------------------------------------------------------------------

#[derive(Debug, Deserialize)]
pub(super) struct CallbackQuery {
    code: Option<String>,
    state: Option<String>,
    error: Option<String>,
}

pub(super) async fn oauth_callback(
    State(state): State<Arc<NodeState>>,
    Query(query): Query<CallbackQuery>,
) -> Result<Redirect, (StatusCode, Json<Value>)> {
    if let Some(refused) = &query.error {
        return Err(err(
            StatusCode::BAD_REQUEST,
            format!("google refused the gmail connection: {refused}"),
        ));
    }
    let (Some(code), Some(nonce)) = (&query.code, &query.state) else {
        return Err(err(
            StatusCode::BAD_REQUEST,
            "gmail callback is missing required parameters",
        ));
    };
    let Some((tenant_id, project_scope, _actor, verifier)) = state
        .db
        .consume_gmail_oauth_state(nonce)
        .await
        .map_err(db_err)?
    else {
        return Err(err(
            StatusCode::UNAUTHORIZED,
            "gmail connect state is unknown or expired",
        ));
    };
    let settings = app_settings(&state)?;
    let oauth = adapter(&settings)?;
    let grant = oauth
        .exchange_code(code, oauth2::PkceCodeVerifier::new(verifier))
        .await
        .map_err(|e| err(StatusCode::BAD_GATEWAY, e.to_string()))?;
    // Fail closed on a grant that does not carry the one
    // read-only scope. An omitted scope field means "as
    // requested" (RFC 6749 section 5.1); a present scope that
    // lacks gmail.readonly is a different grant than the one
    // this channel asked for.
    if !grant.scope.is_empty()
        && !grant
            .scope
            .split(' ')
            .any(|scope| scope == crate::fiat_gmail::GMAIL_READONLY_SCOPE)
    {
        return Err(err(
            StatusCode::BAD_GATEWAY,
            "google granted a scope other than gmail.readonly",
        ));
    }
    let client = GmailClient::new(&settings.api_base)
        .map_err(|e| err(StatusCode::BAD_GATEWAY, e.to_string()))?;
    let profile = client
        .profile(&grant.access_token)
        .await
        .map_err(|e| err(StatusCode::BAD_GATEWAY, e.to_string()))?;
    store_tokens(&state, tenant_id, project_scope, &profile, &grant).await?;
    Ok(Redirect::to("/#gmail"))
}

/// Store one token value in the secret provider under
/// `name`; returns the reference and fingerprint the
/// database is allowed to keep.
fn put_token(
    state: &NodeState,
    name: &str,
    value: &str,
) -> Result<(SecretRef, String), (StatusCode, Json<Value>)> {
    state
        .secrets
        .put(name, &SecretString::from(value.to_string()))
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e))
}

/// Store a grant's tokens in the secret provider and persist
/// only references and fingerprints. The connection id is
/// stable across reconnects, so the secret names are too;
/// replaced token secrets are deleted best-effort after the
/// new references are safely stored.
async fn store_tokens(
    state: &NodeState,
    tenant_id: Uuid,
    project_scope: Option<Uuid>,
    profile: &crate::fiat_gmail::client::GmailProfile,
    grant: &crate::fiat_gmail::TokenGrant,
) -> Result<GmailConnectionRecord, (StatusCode, Json<Value>)> {
    let previous = state
        .db
        .get_gmail_connection(tenant_id, project_scope)
        .await
        .map_err(db_err)?;
    let connection_id = previous
        .as_ref()
        .map_or_else(Uuid::new_v4, |record| record.id);
    let access_name = format!("gmail-{connection_id}-access-token");
    let (access_ref, access_fingerprint) = put_token(state, &access_name, &grant.access_token)?;
    let refresh = match &grant.refresh_token {
        Some(token) => {
            let refresh_name = format!("gmail-{connection_id}-refresh-token");
            Some(put_token(state, &refresh_name, token)?)
        }
        None => None,
    };
    let refresh_parts = refresh
        .as_ref()
        .map(|(reference, fingerprint)| (reference.as_str(), fingerprint.as_str()));
    let record = state
        .db
        .upsert_gmail_connection(
            tenant_id,
            project_scope,
            &profile.email_address,
            access_ref.as_str(),
            &access_fingerprint,
            refresh_parts,
            grant.expires_in.map(|secs| secs as i64),
        )
        .await
        .map_err(db_err)?;
    // The watermark starts at the connect moment: alerts
    // that arrived before the connection existed are not
    // this channel's evidence.
    state
        .db
        .set_gmail_watermark(record.id, &profile.history_id)
        .await
        .map_err(db_err)?;
    if let Some(previous) = previous {
        for old in [previous.access_token_ref, previous.refresh_token_ref]
            .into_iter()
            .flatten()
        {
            if old != access_ref.as_str()
                && refresh_parts.is_none_or(|(reference, _)| old != reference)
            {
                if let Ok(reference) = SecretRef::parse(&old) {
                    let _ = state.secrets.delete(&reference);
                }
            }
        }
    }
    Ok(record)
}

// ------------------------------------------------------------------
// Status and oversight reads.
// ------------------------------------------------------------------

async fn connection_in_scope(
    state: &NodeState,
    tenant_id: Uuid,
    project_scope: Option<Uuid>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    // A disconnected connection reads as no connection: the
    // row remains for audit, but the scope has no live
    // channel until it connects again. A broken connection
    // still reads, so its owner can see and repair it.
    let connection = state
        .db
        .get_gmail_connection(tenant_id, project_scope)
        .await
        .map_err(db_err)?
        .filter(|record| record.status != "disconnected")
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "no gmail connection".to_string()))?;
    Ok(Json(json!({ "connection": connection_json(&connection) })))
}

pub(super) async fn operator_connection(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Read).await?;
    connection_in_scope(&state, claims.tenant_id, None).await
}

pub(super) async fn merchant_connection(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(project_id): Path<Uuid>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate_project(&state, &claims, Action::Read, project_id).await?;
    connection_in_scope(&state, claims.tenant_id, Some(project_id)).await
}

/// The operator's read-only oversight: every connection in
/// his tenant, his own and his merchants', health fields
/// only (the same public shape; it carries no token material
/// and no alert contents).
pub(super) async fn list_connections(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Read).await?;
    let node_scope = state
        .db
        .is_node_scope_tenant(claims.tenant_id)
        .await
        .map_err(db_err)?;
    let connections = if node_scope {
        state
            .db
            .list_gmail_connections_in_node(claims.tenant_id)
            .await
    } else {
        state.db.list_gmail_connections(claims.tenant_id).await
    }
    .map_err(db_err)?;
    let list: Vec<Value> = connections.iter().map(connection_json).collect();
    Ok(Json(json!({ "connections": list })))
}

// ------------------------------------------------------------------
// Allowlist: the merchant configures his own bank senders
// inside his own project scope; the operator configures his
// own in the tenant scope. There is deliberately no route
// by which the operator edits a merchant's allowlist
// (oversight is read-only).
// ------------------------------------------------------------------

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct AllowlistEntryBody {
    sender: String,
    dkim_domain: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct AllowlistBody {
    allowlist: Vec<AllowlistEntryBody>,
}

async fn update_allowlist_in_scope(
    state: &NodeState,
    claims: &SessionClaims,
    project_scope: Option<Uuid>,
    entries: Vec<AllowlistEntryBody>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    if entries.len() > 20 {
        return Err(err(
            StatusCode::UNPROCESSABLE_ENTITY,
            "allowlist is limited to 20 bank senders".to_string(),
        ));
    }
    // Validate strictly, then store the canonical form
    // (lowercased) the trust gate compares against.
    let mut canonical = Vec::with_capacity(entries.len());
    for entry in &entries {
        let sender = entry.sender.trim().to_lowercase();
        let dkim_domain = entry.dkim_domain.trim().to_lowercase();
        if !sender.contains('@') || !dkim_domain.contains('.') {
            return Err(err(
                StatusCode::UNPROCESSABLE_ENTITY,
                "allowlist entries need a sender address and a bank domain".to_string(),
            ));
        }
        canonical.push(json!({ "sender": sender, "dkimDomain": dkim_domain }));
    }
    let updated = state
        .db
        .update_gmail_allowlist(claims.tenant_id, project_scope, &Value::Array(canonical))
        .await
        .map_err(db_err)?
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "no gmail connection".to_string()))?;
    Ok(Json(json!({ "connection": connection_json(&updated) })))
}

pub(super) async fn update_allowlist_operator(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Json(body): Json<AllowlistBody>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Update).await?;
    update_allowlist_in_scope(&state, &claims, None, body.allowlist).await
}

pub(super) async fn update_allowlist_merchant(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(project_id): Path<Uuid>,
    Json(body): Json<AllowlistBody>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate_project(&state, &claims, Action::Update, project_id).await?;
    update_allowlist_in_scope(&state, &claims, Some(project_id), body.allowlist).await
}

// ------------------------------------------------------------------
// Disconnect: delete the token values, stop polling, mark
// the connection disconnected. Revocation at Google is
// best-effort; local deletion proceeds whatever it returns.
// ------------------------------------------------------------------

async fn disconnect_in_scope(
    state: &NodeState,
    claims: &SessionClaims,
    project_scope: Option<Uuid>,
    id: Uuid,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let before = state
        .db
        .disconnect_gmail_connection(claims.tenant_id, project_scope, id)
        .await
        .map_err(db_err)?
        .ok_or_else(|| {
            err(
                StatusCode::NOT_FOUND,
                "gmail connection not found or already disconnected".to_string(),
            )
        })?;
    if let Some(access_ref) = &before.access_token_ref {
        if let Ok(reference) = SecretRef::parse(access_ref) {
            if let Ok(value) = state.secrets.get(&reference) {
                if let Ok(settings) = app_settings(state) {
                    if let Ok(oauth) = adapter(&settings) {
                        let _ = oauth.revoke(value.expose_secret()).await;
                    }
                }
            }
        }
    }
    for stored in [&before.access_token_ref, &before.refresh_token_ref]
        .into_iter()
        .flatten()
    {
        if let Ok(reference) = SecretRef::parse(stored) {
            let _ = state.secrets.delete(&reference);
        }
    }
    let mut after = before.clone();
    after.status = "disconnected".to_string();
    after.access_token_ref = None;
    after.refresh_token_ref = None;
    Ok(Json(json!({ "connection": connection_json(&after) })))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct DisconnectBody {
    id: Uuid,
}

pub(super) async fn disconnect_operator(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Json(body): Json<DisconnectBody>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Update).await?;
    disconnect_in_scope(&state, &claims, None, body.id).await
}

pub(super) async fn disconnect_merchant(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(project_id): Path<Uuid>,
    Json(body): Json<DisconnectBody>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate_project(&state, &claims, Action::Update, project_id).await?;
    disconnect_in_scope(&state, &claims, Some(project_id), body.id).await
}
