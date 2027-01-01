//! Email outbox viewer HTTP handler (story N7): the read
//! route the Channels screen binds. Until this packet the
//! `email_outbox` table had producers and a drain job but no
//! HTTP read at all, so a queued or failed email was invisible
//! to the operator.
//!
//! Rules kept:
//! - Read-only: this module mounts exactly one GET. Sending,
//!   retrying and deleting stay with the outbox job; there is
//!   no write route here.
//! - Operator-only, through Casbin alone: the handler requires
//!   a session and the `settings` read permission in the
//!   caller's tenant domain (the same gate the node settings
//!   surface uses) — no inline role check. The outbox rows
//!   carry no tenant column (one queue for the whole node,
//!   migration 0022), so the tenant-domain Casbin gate is the
//!   tenancy boundary: merchant-scoped policies do not hold
//!   `settings` read and are refused.
//! - No params, ever: a `password_reset` row's params carry
//!   the raw reset token. The persistence read behind this
//!   route does not select the params column, and the response
//!   shape below has no field that could carry it. What the
//!   viewer shows is delivery state only: template, recipient,
//!   status, attempts, the sanitised error category, and the
//!   queue and send times.

use serde::Serialize;

use super::NodeState;
use crate::db::EmailOutboxViewRecord;
use crate::rbac::{authorize_tenant, Action, Resource};

pub(super) fn mount_email_outbox_routes(
    router: axum::Router<std::sync::Arc<NodeState>>,
) -> axum::Router<std::sync::Arc<NodeState>> {
    let viewer = axum::Router::new().route("/api/email/outbox", axum::routing::get(list_outbox));
    router.merge(viewer)
}

#[derive(Debug, serde::Deserialize)]
pub(super) struct OutboxQuery {
    limit: Option<i64>,
}

/// The public viewer shape of one outbox row. Delivery state
/// only — see the module rules on why no params field exists.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct OutboxEmailJson {
    id: uuid::Uuid,
    template: String,
    recipient: String,
    status: String,
    attempts: i32,
    last_error: Option<String>,
    created_at: String,
    sent_at: Option<String>,
}

impl From<&EmailOutboxViewRecord> for OutboxEmailJson {
    fn from(record: &EmailOutboxViewRecord) -> Self {
        let EmailOutboxViewRecord {
            id,
            template,
            recipient,
            status,
            attempts,
            last_error,
            created_at,
            sent_at,
        } = record.clone();
        Self {
            id,
            template,
            recipient,
            status,
            attempts,
            last_error,
            created_at: created_at.to_string(),
            sent_at: sent_at.map(|t| t.to_string()),
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct OutboxListJson {
    emails: Vec<OutboxEmailJson>,
}

async fn list_outbox(
    axum::extract::State(state): axum::extract::State<std::sync::Arc<NodeState>>,
    headers: axum::http::HeaderMap,
    axum::extract::Query(query): axum::extract::Query<OutboxQuery>,
) -> Result<axum::Json<OutboxListJson>, (axum::http::StatusCode, axum::Json<serde_json::Value>)> {
    let claims = super::session::require_auth(&state, &headers).await?;
    let allowed = authorize_tenant(&state.db, &claims, Resource::Settings, Action::Read).await;
    if !allowed {
        return Err(super::session::err(
            axum::http::StatusCode::FORBIDDEN,
            "insufficient role",
        ));
    }
    let limit = query.limit.unwrap_or(50);
    match state.db.list_email_outbox(limit).await {
        Ok(rows) => Ok(axum::Json(OutboxListJson {
            emails: rows.iter().map(OutboxEmailJson::from).collect(),
        })),
        Err(error) => Err(super::session::err(
            axum::http::StatusCode::INTERNAL_SERVER_ERROR,
            error.to_string(),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::OffsetDateTime;

    /// The viewer shape carries delivery state and nothing
    /// else: no params field exists that a reset token could
    /// ride out on.
    #[test]
    fn viewer_shape_has_delivery_state_and_no_params() {
        let record = EmailOutboxViewRecord {
            id: uuid::Uuid::nil(),
            template: "password_reset".to_string(),
            recipient: "merchant@example.test".to_string(),
            status: "pending".to_string(),
            attempts: 2,
            last_error: Some("provider_unreachable".to_string()),
            created_at: OffsetDateTime::from_unix_timestamp(1_767_225_600)
                .expect("fixture timestamp"),
            sent_at: None,
        };
        let value = serde_json::to_value(OutboxEmailJson::from(&record)).expect("serialises");
        assert_eq!(value["template"], "password_reset");
        assert_eq!(value["recipient"], "merchant@example.test");
        assert_eq!(value["status"], "pending");
        assert_eq!(value["attempts"], 2);
        assert_eq!(value["lastError"], "provider_unreachable");
        assert!(value["sentAt"].is_null());
        assert!(value.get("params").is_none());
    }
}
