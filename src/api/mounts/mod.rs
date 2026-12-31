//! Per-area route mounts for the routes declared beside the
//! shared state (packet REG-SPLIT). `state.rs` calls the one
//! central list below; a new area adds its own file in this
//! folder and one line here, and touches nothing else shared.
//! The areas live beside the state (rather than in `super`)
//! because `src/api.rs` sits at its ratcheted line cap, the
//! same reason the state itself was split out.

use std::sync::Arc;

use super::NodeState;

#[cfg(feature = "blacklist-monitor")]
mod blacklist;
mod config_surface;
mod rbac;
mod secrets;
#[cfg(feature = "fiat-whop")]
mod whop;

/// Mounts the default-off feature routes declared beside the
/// shared state. Called from `build_router` in the mount chain
/// (through `state.rs`, which re-exports this list).
pub(super) fn mount_state_feature_routes(
    router: axum::Router<Arc<NodeState>>,
) -> axum::Router<Arc<NodeState>> {
    let router = secrets::mount(router);
    let router = config_surface::mount(rbac::mount(router));
    #[cfg(feature = "blacklist-monitor")]
    let router = blacklist::mount(router);
    #[cfg(feature = "fiat-whop")]
    let router = whop::mount(router);
    router
}
