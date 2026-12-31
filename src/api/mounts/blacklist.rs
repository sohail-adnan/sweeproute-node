//! Issuer blacklist route mount (feature `blacklist-monitor`,
//! C33). The routes module itself stays at
//! `src/api/blacklist.rs`; this file is only its mount point
//! in the central list.

use std::sync::Arc;

use crate::api::NodeState;

#[path = "../blacklist.rs"]
pub(in crate::api) mod blacklist_routes;

pub(super) fn mount(router: axum::Router<Arc<NodeState>>) -> axum::Router<Arc<NodeState>> {
    blacklist_routes::mount_blacklist_routes(router)
}
