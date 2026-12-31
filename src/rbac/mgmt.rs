//! Casbin RBAC policy management and introspection (story U4).

use casbin::{CoreApi, MgmtApi};
use uuid::Uuid;

use crate::auth::SessionClaims;
use crate::db::NodeDb;

use super::{
    default_rules_for_scope, load_scope_enforcer, tenant_domain, Action, PermissionPair,
    PolicyTuple, Resource, Role, Scope,
};

fn scope_domain(tenant_id: Uuid, scope: Scope) -> String {
    match scope {
        Scope::Tenant => tenant_domain(tenant_id),
        Scope::Project => format!("tenant:{tenant_id}:project:*"),
    }
}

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
/// Casbin's `add_policy` / `remove_policy` management API, then persists
/// the enforcer's resulting policy set.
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
    let mut defaults = Vec::new();
    for s in [Scope::Tenant, Scope::Project] {
        for (r, res, act) in default_rules_for_scope(s) {
            defaults.push((
                s.as_str().to_string(),
                r.as_str().to_string(),
                res.as_str().to_string(),
                act.as_str().to_string(),
            ));
        }
    }
    db.seed_rbac_rules_if_uninitialized(tenant_id, &defaults)
        .await
        .map_err(|e| e.to_string())?;

    let scope = role.scope();
    let domain = scope_domain(tenant_id, scope);
    let mut enforcer = load_scope_enforcer(db, tenant_id, &domain, scope, None)
        .await
        .ok_or_else(|| "failed to load Casbin enforcer".to_string())?;

    let rule = vec![
        role.as_str().to_string(),
        domain,
        resource.as_str().to_string(),
        action.as_str().to_string(),
    ];
    let changed = if grant {
        enforcer.add_policy(rule).await.map_err(|e| e.to_string())?
    } else {
        enforcer
            .remove_policy(rule)
            .await
            .map_err(|e| e.to_string())?
    };

    if changed {
        let updated: Vec<(String, String, String)> = enforcer
            .get_policy()
            .into_iter()
            .filter(|r| r.len() >= 4)
            .map(|r| (r[0].clone(), r[2].clone(), r[3].clone()))
            .collect();
        db.save_rbac_rules(tenant_id, scope.as_str(), &updated)
            .await
            .map_err(|e| e.to_string())?;
    }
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
    let mut out = Vec::new();
    for resource in Resource::ALL {
        for action in Action::ALL {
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
