//! Secret-manager route mount (story U2). The routes module
//! itself stays at `src/api/secrets.rs`; this file is only its
//! mount point in the central list.

use std::sync::Arc;

use crate::api::NodeState;

#[path = "../secrets.rs"]
pub(in crate::api) mod secrets;

pub(super) fn mount(router: axum::Router<Arc<NodeState>>) -> axum::Router<Arc<NodeState>> {
    secrets::mount_secret_routes(router)
}
