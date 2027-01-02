use sqlx::Row;
use uuid::Uuid;

use super::projects::project_record;
use super::records::fetch_optional_mapped;
use super::{NodeDb, ProjectRecord, UPDATE_PROJECT_WEBHOOK_SQL};

impl NodeDb {
    /// Sets/clears a project's webhook URL and/or replaces its secret
    /// reference, tenant-scoped. The secret value lives only in the file
    /// provider (C13); the database stores ref + fingerprint and any legacy
    /// sealed copy is wiped. `webhook_url: None` leaves the URL unchanged;
    /// `Some(None)` clears it. Returns `None` for an unknown/cross-tenant project.
    #[allow(clippy::option_option)] // absent vs null vs value
    pub async fn update_project_webhook(
        &self,
        tenant_id: Uuid,
        project_id: Uuid,
        webhook_url: Option<Option<&str>>,
        secret_ref: Option<(&str, &str)>,
    ) -> Result<Option<(ProjectRecord, Option<String>)>, sqlx::Error> {
        let (reference, fingerprint) = match secret_ref {
            Some((r, f)) => (Some(r), Some(f)),
            None => (None, None),
        };
        fetch_optional_mapped(
            &self.pool,
            sqlx::query(UPDATE_PROJECT_WEBHOOK_SQL)
                .bind(project_id)
                .bind(tenant_id)
                .bind(webhook_url.is_some())
                .bind(webhook_url.flatten())
                .bind(reference)
                .bind(fingerprint),
            |r| (project_record(r), r.get("replaced_webhook_secret_ref")),
        )
        .await
    }
}
