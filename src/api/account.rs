//! Account handlers: first-run setup, login, TOTP enrolment and user
//! invites (split from `api.rs` for SR-QUAL-04; behaviour unchanged,
//! routes and wire shapes identical).

mod auth;
mod totp;
mod users;

use std::sync::Arc;

use auth::{login, setup_root, setup_status};
use totp::{totp_disable, totp_setup, totp_verify};
use users::{
    change_password, invite_user, list_users, operator_password_reset, password_reset_complete,
    password_reset_request,
};

use super::NodeState;

/// Core account routes (setup, login, TOTP, change-password and the
/// user list/invite), mounted by `build_router` in `api.rs`.
pub(super) fn mount_account_routes(
    router: axum::Router<Arc<NodeState>>,
) -> axum::Router<Arc<NodeState>> {
    use axum::routing::{get, post};
    router
        .route("/api/auth/setup-status", get(setup_status))
        .route("/api/auth/setup", post(setup_root))
        .route("/api/auth/login", post(login))
        .route("/api/auth/totp/setup", post(totp_setup))
        .route("/api/auth/totp/verify", post(totp_verify))
        .route("/api/auth/totp/disable", post(totp_disable))
        .route("/api/auth/change-password", post(change_password))
        .route(
            "/api/auth/password-reset/request",
            post(password_reset_request),
        )
        .route(
            "/api/auth/password-reset/complete",
            post(password_reset_complete),
        )
        .route("/api/users", get(list_users).post(invite_user))
        .route(
            "/api/users/{id}/password-reset",
            post(operator_password_reset),
        )
}
