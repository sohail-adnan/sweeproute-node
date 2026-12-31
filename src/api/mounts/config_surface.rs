//! Central-configuration route mount (story N9). The routes
//! module itself stays at `src/api/config_surface.rs`; this file
//! is only its mount point in the central list. The signature is
//! spelled in full so this file carries no import block of its
//! own.

#[path = "../config_surface.rs"]
pub(in crate::api) mod config_surface_routes;

pub(super) fn mount(
    router: axum::Router<std::sync::Arc<crate::api::NodeState>>,
) -> axum::Router<std::sync::Arc<crate::api::NodeState>> {
    config_surface_routes::mount_config_surface_routes(router)
}
