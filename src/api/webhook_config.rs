use std::sync::Arc;

use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

use super::{
    delete_secret_ref, err, is_safe_webhook_url, random_hex, require_auth, NodeState,
    SecretProvider,
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct UpdateProjectWebhookReq {
    /// Present (string or null) sets/clears the URL; absent leaves it unchanged.
    #[serde(default, deserialize_with = "double_option")]
    #[allow(clippy::option_option)] // absent vs null vs value
    webhook_url: Option<Option<String>>,
    /// Caller-chosen secret (stored in the secret provider, never echoed back).
    #[serde(default)]
    webhook_secret: Option<String>,
    /// Generate a fresh secret and return it once.
    #[serde(default)]
    rotate_secret: bool,
}

#[allow(clippy::option_option)] // absent vs null vs value
fn double_option<'de, D>(deserializer: D) -> Result<Option<Option<String>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(Some(Option::deserialize(deserializer)?))
}

/// Merchant webhook configuration after project creation (P0-5): set/clear
/// the delivery URL and set/rotate the signing secret, tenant-scoped,
/// SSRF-validated; the secret value goes to the file provider, only a
/// `secret://` reference + fingerprint reach the database (C13).
pub(super) async fn update_project_webhook(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(project_id): Path<Uuid>,
    Json(body): Json<UpdateProjectWebhookReq>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    if !crate::rbac::authorize_project(
        &state.db,
        &claims,
        crate::rbac::Resource::Project,
        crate::rbac::Action::Update,
        project_id,
    )
    .await
    {
        return Err(err(StatusCode::FORBIDDEN, "insufficient role"));
    }
    if body.webhook_url.is_none() && body.webhook_secret.is_none() && !body.rotate_secret {
        return Err(err(
            StatusCode::BAD_REQUEST,
            "nothing to update: provide webhookUrl, webhookSecret, or rotateSecret",
        ));
    }
    if body.webhook_secret.is_some() && body.rotate_secret {
        return Err(err(
            StatusCode::BAD_REQUEST,
            "provide webhookSecret or rotateSecret, not both",
        ));
    }
    let webhook_url: Option<Option<&str>> = match &body.webhook_url {
        None => None,
        Some(None) => Some(None),
        Some(Some(url)) => {
            let url = url.trim();
            if url.is_empty() {
                Some(None)
            } else if !is_safe_webhook_url(url) {
                return Err(err(
                    StatusCode::BAD_REQUEST,
                    "webhookUrl rejected by SSRF policy",
                ));
            } else {
                Some(Some(url))
            }
        }
    };
    let return_secret = body.rotate_secret;
    let new_secret = if body.rotate_secret {
        Some(secrecy::SecretString::from(format!(
            "whsec_{}",
            random_hex(24)
        )))
    } else if let Some(secret) = body.webhook_secret {
        if !(16..=256).contains(&secret.len()) {
            return Err(err(
                StatusCode::BAD_REQUEST,
                "webhookSecret must be 16..=256 characters",
            ));
        }
        Some(secrecy::SecretString::from(secret))
    } else {
        None
    };
    // Random provider name: never overwrite another project's secret file
    // before the tenant-scoped update proves ownership.
    let stored_ref = match &new_secret {
        Some(secret) => Some(
            state
                .secrets
                .put(&format!("webhook-{}", Uuid::new_v4()), secret)
                .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e))?,
        ),
        None => None,
    };
    let secret_arg = stored_ref
        .as_ref()
        .map(|(reference, fingerprint)| (reference.as_str(), fingerprint.as_str()));
    let (project, previous_secret_ref) = match state
        .db
        .update_project_webhook(claims.tenant_id, project_id, webhook_url, secret_arg)
        .await
    {
        Ok(Some(updated)) => updated,
        Ok(None) => {
            if let Some((reference, _)) = &stored_ref {
                delete_secret_ref(&state, reference.as_str());
            }
            return Err(err(StatusCode::NOT_FOUND, "project not found"));
        }
        Err(e) => {
            if let Some((reference, _)) = &stored_ref {
                delete_secret_ref(&state, reference.as_str());
            }
            return Err(err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()));
        }
    };
    if let (Some((new_ref, _)), Some(previous_ref)) = (&stored_ref, previous_secret_ref.as_deref())
        && previous_ref != new_ref.as_str()
    {
        delete_secret_ref(&state, previous_ref);
    }
    state
        .db
        .write_audit(
            claims.tenant_id,
            Some(claims.user_id),
            "project.webhook_updated",
            json!({
                "projectId": project_id,
                "urlChanged": body.webhook_url.is_some(),
                "secretChanged": stored_ref.is_some(),
            }),
        )
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let mut resp = json!({ "project": project });
    if return_secret && let Some(secret) = new_secret.as_ref() {
        resp["webhookSecret"] = json!(secrecy::ExposeSecret::expose_secret(secret));
    }
    Ok(Json(resp))
}

#[cfg_attr(not(feature = "webhook"), allow(dead_code))]
pub(super) async fn list_webhook_deliveries(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    let list = state
        .db
        .list_webhook_deliveries(claims.tenant_id, 100)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(json!({ "deliveries": list })))
}

#[cfg_attr(not(feature = "webhook"), allow(dead_code))]
pub(super) async fn retry_webhook_delivery(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(webhook_id): Path<Uuid>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    let allowed = match claims.role.parse::<crate::rbac::Role>() {
        Ok(role) if role.is_tenant_scoped() => {
            crate::rbac::authorize_tenant(
                &state.db,
                &claims,
                crate::rbac::Resource::Project,
                crate::rbac::Action::Update,
            )
            .await
        }
        Ok(role) if role.is_project_scoped() => {
            let project_id = state
                .db
                .webhook_delivery_project_id(claims.tenant_id, webhook_id)
                .await
                .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
            match project_id {
                Some(project_id) => {
                    crate::rbac::authorize_project(
                        &state.db,
                        &claims,
                        crate::rbac::Resource::Project,
                        crate::rbac::Action::Update,
                        project_id,
                    )
                    .await
                }
                None => false,
            }
        }
        _ => false,
    };
    if !allowed {
        return Err(err(StatusCode::FORBIDDEN, "insufficient role"));
    }
    match state
        .db
        .retry_webhook(claims.tenant_id, webhook_id)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    {
        crate::db::RetryWebhookOutcome::Requeued => {
            Ok(Json(json!({ "requeued": true, "id": webhook_id })))
        }
        crate::db::RetryWebhookOutcome::NotFound => {
            Err(err(StatusCode::NOT_FOUND, "webhook delivery not found"))
        }
        crate::db::RetryWebhookOutcome::NotRetryable => Err(err(
            StatusCode::CONFLICT,
            "only a dead-lettered (failed) webhook delivery can be retried",
        )),
    }
}
