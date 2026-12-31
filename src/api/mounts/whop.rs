//! Whop fiat-gateway route mount (feature `fiat-whop`, C39).
//! The routes module itself stays at
//! `src/api/whop_gateway.rs`; this file is only its mount
//! point in the central list.

use std::sync::Arc;

use crate::api::NodeState;

#[path = "../whop_gateway.rs"]
pub(in crate::api) mod whop_gateway;

pub(super) fn mount(router: axum::Router<Arc<NodeState>>) -> axum::Router<Arc<NodeState>> {
    whop_gateway::mount_whop_routes(router)
}
