//! Casbin RBAC policy management and introspection (story U4).

use casbin::{CoreApi, MgmtApi};
use uuid::Uuid;

use crate::auth::SessionClaims;
use crate::db::NodeDb;

use super::{
    load_scope_enforcer, scope_domain, seed_tenant_defaults_if_uninitialized, Action,
    PermissionPair, PolicyTuple, Resource, Role, Scope,
};

/// Reads the enforced `p` policy tuples directly from the Casbin enforcer.
pub async fn list_enforced_policies(
    db: &NodeDb,
    tenant_id: Uuid,
) -> Result<Vec<PolicyTuple>, String> {
    let mut out = Vec::new();
    for scope in [Scope::Tenant, Scope::Project] {
        let domain = scope_domain(tenant_id, scope);
        let enforcer = load_scope_enforcer(db, tenant_id, &domain, scope, None)
            .await
            .ok_or_else(|| "failed to load Casbin enforcer".to_string())?;
        for rule in enforcer.get_policy() {
            if rule.len() >= 4 {
                out.push(PolicyTuple {
                    scope: scope.as_str().to_string(),
                    role: rule[0].clone(),
                    domain: rule[1].clone(),
                    resource: rule[2].clone(),
                    action: rule[3].clone(),
                });
            }
        }
    }
    Ok(out)
}

/// Returns `(granted, available)` permissions for `role`, read from the Casbin enforcer.
pub async fn role_permissions(
    db: &NodeDb,
    tenant_id: Uuid,
    role: Role,
) -> Result<(Vec<PermissionPair>, Vec<PermissionPair>), String> {
    let scope = role.scope();
    let domain = scope_domain(tenant_id, scope);
    let enforcer = load_scope_enforcer(db, tenant_id, &domain, scope, None)
        .await
        .ok_or_else(|| "failed to load Casbin enforcer".to_string())?;
    let granted_set: std::collections::HashSet<(String, String)> = enforcer
        .get_policy()
        .into_iter()
        .filter(|r| r.len() >= 4 && r[0] == role.as_str())
        .map(|r| (r[2].clone(), r[3].clone()))
        .collect();

    let mut granted = Vec::new();
    let mut available = Vec::new();
    for resource in Resource::ALL {
        for action in Action::ALL {
            let pair = PermissionPair {
                resource: resource.as_str().to_string(),
                action: action.as_str().to_string(),
            };
            if granted_set.contains(&(pair.resource.clone(), pair.action.clone())) {
                granted.push(pair);
            } else {
                available.push(pair);
            }
        }
    }
    Ok((granted, available))
}

/// Grants or revokes a `(resource, action)` permission for `role` through
/// Casbin's `add_policy` / `remove_policy` management API, auto-persisting
/// directly into `casbin_rule` via the adapter.
pub async fn mutate_role_permission(
    db: &NodeDb,
    tenant_id: Uuid,
    role: Role,
    resource: Resource,
    action: Action,
    grant: bool,
) -> Result<bool, String> {
    if !grant
        && role == Role::Root
        && resource == Resource::Policy
        && matches!(action, Action::Read | Action::Update)
    {
        return Err("Cannot remove policy:read or policy:update from root.".to_string());
    }
    seed_tenant_defaults_if_uninitialized(db, tenant_id).await?;

    let scope = role.scope();
    let domain = scope_domain(tenant_id, scope);
    let mut enforcer = load_scope_enforcer(db, tenant_id, &domain, scope, None)
        .await
        .ok_or_else(|| "failed to load Casbin enforcer".to_string())?;

    let policy_rule = vec![
        role.as_str().to_string(),
        domain,
        resource.as_str().to_string(),
        action.as_str().to_string(),
    ];
    let changed = if grant {
        enforcer
            .add_policy(policy_rule)
            .await
            .map_err(|e| e.to_string())?
    } else {
        enforcer
            .remove_policy(policy_rule)
            .await
            .map_err(|e| e.to_string())?
    };
    Ok(changed)
}

/// Evaluates the caller's own effective permissions through the Casbin enforcer.
pub async fn caller_permissions(db: &NodeDb, claims: &SessionClaims) -> Vec<PermissionPair> {
    let Ok(role) = claims.role.parse::<Role>() else {
        return Vec::new();
    };
    let scope = role.scope();
    let domain = scope_domain(claims.tenant_id, scope);
    let subject = claims.user_id.to_string();
    let Some(enforcer) =
        load_scope_enforcer(db, claims.tenant_id, &domain, scope, Some((&subject, role))).await
    else {
        return Vec::new();
    };
    let is_operator =
        role.is_tenant_scoped() && super::is_operator_or_hybrid_tenant(db, claims.tenant_id).await;
    let mut out = Vec::new();
    for resource in Resource::ALL {
        if role.is_tenant_scoped() && super::is_node_scope_resource(resource) && !is_operator {
            continue;
        }
        for action in Action::ALL {
            if role.is_tenant_scoped()
                && resource == Resource::Merchant
                && action == Action::Create
                && !is_operator
            {
                continue;
            }
            let allowed = enforcer
                .enforce((
                    subject.clone(),
                    domain.clone(),
                    resource.as_str().to_string(),
                    action.as_str().to_string(),
                ))
                .unwrap_or(false);
            if allowed {
                out.push(PermissionPair {
                    resource: resource.as_str().to_string(),
                    action: action.as_str().to_string(),
                });
            }
        }
    }
    out
}
