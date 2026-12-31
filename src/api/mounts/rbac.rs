//! RBAC administration route mount (story U4). The routes
//! module itself stays at `src/api/rbac_admin.rs`; this file
//! is only its mount point in the central list.

use std::sync::Arc;

use crate::api::NodeState;

#[path = "../rbac_admin.rs"]
mod rbac_admin;

pub(super) fn mount(router: axum::Router<Arc<NodeState>>) -> axum::Router<Arc<NodeState>> {
    rbac_admin::mount_rbac_routes(router)
}
