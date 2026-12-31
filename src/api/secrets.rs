//! Secret manager HTTP endpoints (story U2).
//!
//! All reads, reveals, and writes travel through `state.secrets`
//! (`SecretProvider`) only. Listing and metadata never return secret
//! values; revealing a secret requires `operator_admin` (or `root`)
//! via Casbin, a fresh 6-digit TOTP step-up code, and writes a
//! value-free audit record before returning the value once.

use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use secrecy::{ExposeSecret, SecretString};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::api::session::{check_totp_rate_limit, err, require_auth, resolve_totp_secret};
use crate::api::{verify_totp_hex_step, NodeState};
use crate::auth::SessionClaims;
use crate::rbac::{authorize_tenant, Action, Resource};
use crate::secrets::SecretRef;

const DEFAULT_PAGE_LIMIT: usize = 25;
const MAX_PAGE_LIMIT: usize = 100;

pub(super) fn mount_secret_routes(router: Router<Arc<NodeState>>) -> Router<Arc<NodeState>> {
    router
        .route("/api/secrets", get(list_secrets))
        .route("/api/secrets/{name}/metadata", get(secret_metadata))
        .route("/api/secrets/{name}/reveal", post(reveal_secret))
        .route("/api/secrets/{name}", put(update_secret))
}

#[derive(Deserialize)]
struct ListQuery {
    limit: Option<usize>,
    offset: Option<usize>,
    q: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SecretEntrySummary {
    name: String,
    path: String,
    created_unix: Option<u64>,
    expires_unix: Option<u64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RevealBody {
    #[serde(alias = "totp_code")]
    totp_code: String,
}

#[derive(Deserialize)]
struct UpdateBody {
    value: String,
}

async fn require_secret_permission(
    state: &NodeState,
    headers: &HeaderMap,
    action: Action,
) -> Result<SessionClaims, (StatusCode, Json<Value>)> {
    let claims = require_auth(state, headers).await?;
    if !authorize_tenant(&state.db, &claims, Resource::SecretRotation, action).await {
        return Err(err(
            StatusCode::FORBIDDEN,
            "operator_admin permission required for secret management",
        ));
    }
    Ok(claims)
}

async fn list_secrets(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Query(query): Query<ListQuery>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let _claims = require_secret_permission(&state, &headers, Action::Read).await?;
    let (names, bad_entries) = state
        .secrets
        .list_entries()
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e))?;

    let needle = query
        .q
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_ascii_lowercase);

    let filtered: Vec<String> = names
        .into_iter()
        .filter(|name| {
            needle
                .as_ref()
                .is_none_or(|n| name.to_ascii_lowercase().contains(n))
        })
        .collect();

    let total = filtered.len();
    let limit = query
        .limit
        .unwrap_or(DEFAULT_PAGE_LIMIT)
        .clamp(1, MAX_PAGE_LIMIT);
    let offset = query.offset.unwrap_or(0).min(total);

    let mut entries = Vec::new();
    for name in filtered.into_iter().skip(offset).take(limit) {
        if let Ok(reference) = SecretRef::for_name(&name) {
            let meta = state.secrets.metadata(&reference).unwrap_or_default();
            entries.push(SecretEntrySummary {
                name,
                path: reference.as_str().to_string(),
                created_unix: meta.created_unix,
                expires_unix: meta.expires_unix,
            });
        }
    }

    Ok(Json(json!({
        "secrets": entries,
        "total": total,
        "limit": limit,
        "offset": offset,
        "badEntries": bad_entries,
    })))
}

async fn secret_metadata(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(name): Path<String>,
) -> Result<Json<SecretEntrySummary>, (StatusCode, Json<Value>)> {
    let _claims = require_secret_permission(&state, &headers, Action::Read).await?;
    let reference = SecretRef::for_name(&name).map_err(|e| err(StatusCode::BAD_REQUEST, e))?;
    let meta = state
        .secrets
        .metadata(&reference)
        .map_err(|_| err(StatusCode::NOT_FOUND, "Secret entry not found"))?;
    Ok(Json(SecretEntrySummary {
        name: reference.name().to_string(),
        path: reference.as_str().to_string(),
        created_unix: meta.created_unix,
        expires_unix: meta.expires_unix,
    }))
}

async fn reveal_secret(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(name): Path<String>,
    Json(body): Json<RevealBody>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_secret_permission(&state, &headers, Action::Read).await?;
    check_totp_rate_limit(&state, &headers, "secret_reveal")?;

    let user = state
        .db
        .find_user_by_email(&claims.email)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .ok_or_else(|| err(StatusCode::UNAUTHORIZED, "session user not found"))?;

    if !user.totp_enabled {
        return Err(err(
            StatusCode::FORBIDDEN,
            "Two-factor authentication must be enabled before revealing secrets",
        ));
    }

    let totp_secret = resolve_totp_secret(&state, &user)?;
    let matched_step = verify_totp_hex_step(
        totp_secret.expose_secret(),
        body.totp_code.trim(),
        user.last_totp_step,
    )
    .ok_or_else(|| {
        err(
            StatusCode::UNAUTHORIZED,
            "Valid fresh 6-digit one-time code required",
        )
    })?;

    if !state
        .db
        .update_last_totp_step(user.id, matched_step)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    {
        return Err(err(
            StatusCode::UNAUTHORIZED,
            "One-time code already used; wait for the next code",
        ));
    }

    let reference = SecretRef::for_name(&name).map_err(|e| err(StatusCode::BAD_REQUEST, e))?;
    let value = state
        .secrets
        .get(&reference)
        .map_err(|_| err(StatusCode::NOT_FOUND, "Secret entry not found"))?;

    // Audit record writes actor, secret name, and path — NEVER the value.
    state
        .db
        .write_audit(
            claims.tenant_id,
            Some(claims.user_id),
            "secret.revealed",
            json!({
                "secretName": reference.name(),
                "path": reference.as_str(),
                "actor": claims.email,
            }),
        )
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    Ok(Json(json!({
        "name": reference.name(),
        "path": reference.as_str(),
        "value": value.expose_secret(),
    })))
}

async fn update_secret(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(name): Path<String>,
    Json(body): Json<UpdateBody>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_secret_permission(&state, &headers, Action::Update).await?;
    let reference = SecretRef::for_name(&name).map_err(|e| err(StatusCode::BAD_REQUEST, e))?;
    if body.value.is_empty() {
        return Err(err(StatusCode::BAD_REQUEST, "Secret value cannot be empty"));
    }

    let secret_value = SecretString::from(body.value);
    let (stored_ref, _fingerprint) = state
        .secrets
        .put(reference.name(), &secret_value)
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e))?;

    // Audit record writes actor, secret name, and path — NEVER the value.
    state
        .db
        .write_audit(
            claims.tenant_id,
            Some(claims.user_id),
            "secret.updated",
            json!({
                "secretName": stored_ref.name(),
                "path": stored_ref.as_str(),
                "actor": claims.email,
            }),
        )
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    Ok(Json(json!({
        "name": stored_ref.name(),
        "path": stored_ref.as_str(),
        "updated": true,
    })))
}
