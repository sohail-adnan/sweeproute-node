//! RBAC administration routes (story U4): roles, permissions, user-role
//! assignments, enforced Casbin policies, and RBAC audit records.
//! All policy reads/writes travel `crate::rbac` (Casbin enforcer) only.

use std::sync::Arc;

use axum::{
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    routing::{delete, get, post, put},
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

use crate::api::session::{err, require_auth};
use crate::api::NodeState;
use crate::auth::SessionClaims;
use crate::rbac::{
    authorize_tenant, caller_permissions, list_enforced_policies, mutate_role_permission,
    role_permissions, Action, Resource, Role,
};

async fn require_tenant_perm(
    state: &NodeState,
    claims: &SessionClaims,
    resource: Resource,
    action: Action,
    msg: &str,
) -> Result<(), (StatusCode, Json<Value>)> {
    if !authorize_tenant(&state.db, claims, resource, action).await {
        return Err(err(StatusCode::FORBIDDEN, msg));
    }
    Ok(())
}

/// Caller's own effective permissions evaluated by the Casbin enforcer.
async fn get_caller_permissions(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    let permissions = caller_permissions(&state.db, &claims).await;
    Ok(Json(json!({
        "role": claims.role,
        "permissions": permissions,
    })))
}

async fn list_roles(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    require_tenant_perm(
        &state,
        &claims,
        Resource::Policy,
        Action::Read,
        "permission policy:read required to list roles",
    )
    .await?;

    let mut roles = Vec::with_capacity(Role::ALL.len());
    for role in Role::ALL {
        let (granted, _) = role_permissions(&state.db, claims.tenant_id, role)
            .await
            .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e))?;
        roles.push(json!({
            "id": role.as_str(),
            "label": role.label(),
            "scope": if role.is_tenant_scoped() { "tenant" } else { "project" },
            "description": role.description(),
            "grantedCount": granted.len(),
        }));
    }
    Ok(Json(json!({ "roles": roles })))
}

async fn get_role_detail(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(role_id): Path<String>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    require_tenant_perm(
        &state,
        &claims,
        Resource::Policy,
        Action::Read,
        "permission policy:read required to inspect a role",
    )
    .await?;

    let role: Role = role_id
        .parse()
        .map_err(|_| err(StatusCode::NOT_FOUND, "unknown role"))?;
    let (granted, available) = role_permissions(&state.db, claims.tenant_id, role)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e))?;

    Ok(Json(json!({
        "role": {
            "id": role.as_str(),
            "label": role.label(),
            "scope": if role.is_tenant_scoped() { "tenant" } else { "project" },
            "description": role.description(),
        },
        "granted": granted,
        "available": available,
    })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PermissionMutationReq {
    resource: String,
    action: String,
}

async fn apply_permission_change(
    state: &NodeState,
    claims: &SessionClaims,
    role_id: &str,
    req: PermissionMutationReq,
    grant: bool,
) -> Result<(bool, Role, Resource, Action), (StatusCode, Json<Value>)> {
    let role: Role = role_id
        .parse()
        .map_err(|_| err(StatusCode::NOT_FOUND, "unknown role"))?;
    let resource: Resource = req
        .resource
        .parse()
        .map_err(|_| err(StatusCode::BAD_REQUEST, "unknown resource"))?;
    let action: Action = req
        .action
        .parse()
        .map_err(|_| err(StatusCode::BAD_REQUEST, "unknown action"))?;

    let changed =
        mutate_role_permission(&state.db, claims.tenant_id, role, resource, action, grant)
            .await
            .map_err(|e| {
                if e.starts_with("Cannot remove") {
                    err(StatusCode::BAD_REQUEST, e)
                } else {
                    err(StatusCode::INTERNAL_SERVER_ERROR, e)
                }
            })?;

    if changed {
        let audit_action = if grant {
            "rbac.permission.granted"
        } else {
            "rbac.permission.revoked"
        };
        state
            .db
            .write_audit(
                claims.tenant_id,
                Some(claims.user_id),
                audit_action,
                json!({
                    "role": role.as_str(),
                    "scope": if role.is_tenant_scoped() { "tenant" } else { "project" },
                    "resource": resource.as_str(),
                    "action": action.as_str(),
                }),
            )
            .await
            .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    }

    Ok((changed, role, resource, action))
}

async fn grant_permission(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(role_id): Path<String>,
    Json(body): Json<PermissionMutationReq>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    require_tenant_perm(
        &state,
        &claims,
        Resource::Policy,
        Action::Update,
        "permission policy:update required to grant permissions",
    )
    .await?;

    let (changed, role, resource, action) =
        apply_permission_change(&state, &claims, &role_id, body, true).await?;

    Ok(Json(json!({
        "granted": true,
        "changed": changed,
        "role": role.as_str(),
        "resource": resource.as_str(),
        "action": action.as_str(),
    })))
}

async fn revoke_permission(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(role_id): Path<String>,
    Query(query): Query<PermissionMutationReq>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    require_tenant_perm(
        &state,
        &claims,
        Resource::Policy,
        Action::Update,
        "permission policy:update required to revoke permissions",
    )
    .await?;

    let (changed, role, resource, action) =
        apply_permission_change(&state, &claims, &role_id, query, false).await?;

    Ok(Json(json!({
        "revoked": true,
        "changed": changed,
        "role": role.as_str(),
        "resource": resource.as_str(),
        "action": action.as_str(),
    })))
}

async fn list_policies(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    require_tenant_perm(
        &state,
        &claims,
        Resource::Policy,
        Action::Read,
        "permission policy:read required to view enforced policies",
    )
    .await?;

    let policies = list_enforced_policies(&state.db, claims.tenant_id)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(Json(json!({ "policies": policies })))
}

async fn list_assignments(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    require_tenant_perm(
        &state,
        &claims,
        Resource::User,
        Action::Read,
        "permission user:read required to view role assignments",
    )
    .await?;

    let users = state
        .db
        .list_users(claims.tenant_id)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let memberships = state
        .db
        .list_tenant_memberships(claims.tenant_id)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let projects = state
        .db
        .list_projects(claims.tenant_id)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let project_names: std::collections::HashMap<Uuid, String> =
        projects.iter().map(|p| (p.id, p.name.clone())).collect();

    let membership_json: Vec<Value> = memberships
        .into_iter()
        .map(|m| {
            json!({
                "userId": m.user_id,
                "projectId": m.project_id,
                "projectName": project_names.get(&m.project_id).cloned().unwrap_or_default(),
                "role": m.role,
            })
        })
        .collect();

    let project_json: Vec<Value> = projects
        .into_iter()
        .map(|p| json!({ "id": p.id, "name": p.name }))
        .collect();

    Ok(Json(json!({
        "users": users,
        "memberships": membership_json,
        "projects": project_json,
    })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AssignUserRoleReq {
    role: String,
}

async fn assign_user_role(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(user_id): Path<Uuid>,
    Json(body): Json<AssignUserRoleReq>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    require_tenant_perm(
        &state,
        &claims,
        Resource::User,
        Action::Update,
        "permission user:update required to assign user roles",
    )
    .await?;

    let new_role: Role = body
        .role
        .parse()
        .map_err(|_| err(StatusCode::BAD_REQUEST, "invalid role"))?;

    let users = state
        .db
        .list_users(claims.tenant_id)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let target = users
        .iter()
        .find(|u| u.id == user_id)
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "user not found"))?;

    if target.role.parse::<Role>().is_ok_and(Role::is_root) && !new_role.is_root() {
        let roots = state
            .db
            .count_root_users(claims.tenant_id)
            .await
            .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        if roots <= 1 {
            return Err(err(
                StatusCode::BAD_REQUEST,
                "Cannot demote the last root operator.",
            ));
        }
    }

    let updated = state
        .db
        .update_user_role(claims.tenant_id, user_id, new_role.as_str())
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    if !updated {
        return Err(err(StatusCode::NOT_FOUND, "user not found"));
    }

    state
        .db
        .write_audit(
            claims.tenant_id,
            Some(claims.user_id),
            "rbac.user_role.updated",
            json!({
                "targetUserId": user_id,
                "previousRole": target.role,
                "role": new_role.as_str(),
            }),
        )
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    Ok(Json(json!({
        "updated": true,
        "userId": user_id,
        "role": new_role.as_str(),
    })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct UpsertMembershipReq {
    project_id: Uuid,
    role: String,
}

async fn upsert_user_membership(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(user_id): Path<Uuid>,
    Json(body): Json<UpsertMembershipReq>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    require_tenant_perm(
        &state,
        &claims,
        Resource::User,
        Action::Update,
        "permission user:update required to assign project memberships",
    )
    .await?;

    let role: Role = body
        .role
        .parse()
        .map_err(|_| err(StatusCode::BAD_REQUEST, "invalid role"))?;
    if !role.is_project_scoped() {
        return Err(err(
            StatusCode::BAD_REQUEST,
            "Project memberships require a project-scoped role (merchant_admin, project_lead, or viewer).",
        ));
    }

    let saved = state
        .db
        .upsert_membership(claims.tenant_id, user_id, body.project_id, role.as_str())
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    if !saved {
        return Err(err(
            StatusCode::NOT_FOUND,
            "user or project not found in tenant",
        ));
    }

    state
        .db
        .write_audit(
            claims.tenant_id,
            Some(claims.user_id),
            "rbac.membership.updated",
            json!({
                "targetUserId": user_id,
                "projectId": body.project_id,
                "role": role.as_str(),
            }),
        )
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    Ok(Json(json!({
        "saved": true,
        "userId": user_id,
        "projectId": body.project_id,
        "role": role.as_str(),
    })))
}

async fn remove_user_membership(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path((user_id, project_id)): Path<(Uuid, Uuid)>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    require_tenant_perm(
        &state,
        &claims,
        Resource::User,
        Action::Update,
        "permission user:update required to remove project memberships",
    )
    .await?;

    let removed = state
        .db
        .delete_membership(claims.tenant_id, user_id, project_id)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    if !removed {
        return Err(err(StatusCode::NOT_FOUND, "membership not found"));
    }

    state
        .db
        .write_audit(
            claims.tenant_id,
            Some(claims.user_id),
            "rbac.membership.removed",
            json!({
                "targetUserId": user_id,
                "projectId": project_id,
            }),
        )
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    Ok(Json(json!({
        "removed": true,
        "userId": user_id,
        "projectId": project_id,
    })))
}

async fn list_rbac_audit(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    require_tenant_perm(
        &state,
        &claims,
        Resource::Policy,
        Action::Read,
        "permission policy:read required to read RBAC audit log",
    )
    .await?;

    let events = state
        .db
        .list_rbac_audit_logs(claims.tenant_id, 50)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(json!({ "events": events })))
}

/// Mounts RBAC administration routes (story U4).
pub(super) fn mount_rbac_routes(router: Router<Arc<NodeState>>) -> Router<Arc<NodeState>> {
    router
        .route("/api/rbac/me", get(get_caller_permissions))
        .route("/api/rbac/roles", get(list_roles))
        .route("/api/rbac/roles/{role}", get(get_role_detail))
        .route(
            "/api/rbac/roles/{role}/permissions",
            post(grant_permission).delete(revoke_permission),
        )
        .route("/api/rbac/policies", get(list_policies))
        .route("/api/rbac/assignments", get(list_assignments))
        .route("/api/rbac/users/{id}/role", put(assign_user_role))
        .route(
            "/api/rbac/users/{id}/memberships",
            put(upsert_user_membership),
        )
        .route(
            "/api/rbac/users/{id}/memberships/{project_id}",
            delete(remove_user_membership),
        )
        .route("/api/rbac/audit", get(list_rbac_audit))
}
