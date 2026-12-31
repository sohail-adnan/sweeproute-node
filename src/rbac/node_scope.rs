//! Node-scope resource classification and tenant-mode authorization guards (DESIGN §2 D5).

use uuid::Uuid;

use super::{authorize_tenant, Action, Resource, SessionClaims};
use crate::db::NodeDb;

pub(crate) const NODE_SCOPE_RESOURCES: [Resource; 5] = [
    Resource::SecretRotation,
    Resource::Collector,
    Resource::RemotePatch,
    Resource::Sweep,
    Resource::Settings,
];

/// Returns `true` for resources that act on the node itself rather than on
/// tenant data (DESIGN §2 D5). Tenant-domain authorization for these resources
/// additionally requires an `operator` or `hybrid` tenant.
pub(crate) fn is_node_scope_resource(resource: Resource) -> bool {
    NODE_SCOPE_RESOURCES.contains(&resource)
}

/// Returns `true` when `tenant_id` exists and its mode is `operator` or `hybrid`.
/// Fails closed (`false`) if the tenant is missing or any other mode.
pub(crate) async fn is_operator_or_hybrid_tenant(db: &NodeDb, tenant_id: Uuid) -> bool {
    let Ok(Some(tenant)) = db.get_tenant(tenant_id).await else {
        return false;
    };
    matches!(tenant.mode.as_str(), "operator" | "hybrid")
}

/// Authorizes merchant provisioning (`POST /api/merchants`): tenant-domain
/// `(Merchant, Create)` must be granted AND the caller's tenant mode must be
/// `operator` or `hybrid`. Kept in `rbac` so handlers never inspect tenant
/// modes or role strings directly.
pub async fn authorize_provisioning(db: &NodeDb, claims: &SessionClaims) -> bool {
    if !is_operator_or_hybrid_tenant(db, claims.tenant_id).await {
        return false;
    }
    authorize_tenant(db, claims, Resource::Merchant, Action::Create).await
}
