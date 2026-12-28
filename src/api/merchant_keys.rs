use super::session::{err, require_auth};
use super::{random_hex, sha256_hex, NodeState};
use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    Json,
};
use serde_json::{json, Value};
use std::sync::Arc;
use uuid::Uuid;

/// Rotate the merchant API key. The new key is shown once; only its
/// hash is stored and the old key stops working immediately.
pub(super) async fn rotate_project_api_key(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(project_id): Path<Uuid>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    let Some(domain) = crate::rbac::domain_for_project(&claims, project_id) else {
        return Err(err(StatusCode::FORBIDDEN, "insufficient role"));
    };
    if !crate::rbac::authorize(
        &state.db,
        &claims,
        crate::rbac::Resource::ApiKey,
        crate::rbac::Action::Rotate,
        &domain,
    )
    .await
    {
        return Err(err(StatusCode::FORBIDDEN, "insufficient role"));
    }
    let api_key = format!("sr_live_{}", random_hex(24));
    if !state
        .db
        .rotate_project_api_key(claims.tenant_id, project_id, &sha256_hex(&api_key))
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    {
        return Err(err(StatusCode::NOT_FOUND, "merchant not found"));
    }
    state
        .db
        .write_audit(
            claims.tenant_id,
            Some(claims.user_id),
            "project.api_key_rotated",
            json!({ "projectId": project_id }),
        )
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(json!({
        "apiKey": api_key,
        "message": "New API key created. Save it now; it is shown once. The old key no longer works."
    })))
}
