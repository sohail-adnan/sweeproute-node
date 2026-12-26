//! Leased webhook claiming, result recording and dead-letter retry,
//! split from `db.rs` (CONTRACTS.md C16 module-size ratchet).
//! Behaviour unchanged; SQL constants stay in `db.rs`.

use sqlx::Row;
use uuid::Uuid;

use super::{
    NodeDb, ProjectRecord, RetryWebhookOutcome, WebhookDeliveryRecord, WebhookJob,
    CLAIM_DUE_WEBHOOKS_SQL, MARK_WEBHOOK_RESULT_SQL, RETRY_WEBHOOK_SQL,
};

impl NodeDb {
    // -------------------------------------------------------------------------
    // Leased Webhook Claiming / Result / Dead-Letter Retry (P0-5)
    // -------------------------------------------------------------------------

    pub async fn claim_due_webhooks(&self, limit: i64) -> Result<Vec<WebhookJob>, sqlx::Error> {
        let rows = sqlx::query(CLAIM_DUE_WEBHOOKS_SQL)
            .bind(limit.clamp(1, 50))
            .fetch_all(&self.pool)
            .await?;
        Ok(rows
            .into_iter()
            .map(|r| WebhookJob {
                id: r.get("id"),
                event_type: r.get("event_type"),
                payload: r.get("payload"),
                attempts: r.get("attempts"),
                lease_token: r.get("lease_token"),
                webhook_url: r.get("webhook_url"),
                webhook_secret_ref: r.get("webhook_secret_ref"),
            })
            .collect())
    }

    /// Records the outcome of one leased attempt. Returns `false` when the
    /// lease was lost (expired and reclaimed, or already resolved), in which
    /// case nothing is overwritten. `prior_attempts` is the count read at
    /// claim time and is only used to classify/back off; the stored count is
    /// incremented atomically in SQL.
    pub async fn mark_webhook_result(
        &self,
        id: Uuid,
        lease_token: Uuid,
        prior_attempts: i32,
        http_status: Option<i32>,
        permanent: bool,
        error_msg: Option<&str>,
    ) -> Result<bool, sqlx::Error> {
        use sweeproute_core::webhook::{
            classify_delivery_outcome, next_retry_delay_secs, DeliveryOutcome,
        };
        let outcome = classify_delivery_outcome(prior_attempts, http_status, permanent);
        let (status, delay_secs) = match outcome {
            DeliveryOutcome::Delivered => ("delivered", 0),
            DeliveryOutcome::DeadLetter => ("failed", 0),
            DeliveryOutcome::Retry => ("pending", next_retry_delay_secs(prior_attempts + 1)),
        };
        let last_error = if outcome == DeliveryOutcome::Delivered {
            None
        } else {
            error_msg
        };
        let res = sqlx::query(MARK_WEBHOOK_RESULT_SQL)
            .bind(id)
            .bind(lease_token)
            .bind(status)
            .bind(http_status)
            .bind(last_error)
            .bind(delay_secs.to_string())
            .execute(&self.pool)
            .await?;
        Ok(res.rows_affected() > 0)
    }

    pub async fn list_webhook_deliveries(
        &self,
        tenant_id: Uuid,
        limit: i64,
    ) -> Result<Vec<WebhookDeliveryRecord>, sqlx::Error> {
        let rows = sqlx::query(
            "SELECT w.id, w.project_id, w.event_type, w.attempts, w.status,
                    w.last_http_status, w.last_error, w.next_retry_at, w.delivered_at,
                    w.dead_lettered_at, w.lease_expires_at, w.created_at
             FROM webhook_deliveries w
             JOIN projects p ON p.id = w.project_id
             WHERE p.tenant_id = $1
             ORDER BY w.created_at DESC LIMIT $2",
        )
        .bind(tenant_id)
        .bind(limit.clamp(1, 200))
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|r| WebhookDeliveryRecord {
                id: r.get("id"),
                project_id: r.get("project_id"),
                event_type: r.get("event_type"),
                attempts: r.get("attempts"),
                status: r.get("status"),
                last_http_status: r.get("last_http_status"),
                last_error: r.get("last_error"),
                next_retry_at: r.get("next_retry_at"),
                delivered_at: r.get("delivered_at"),
                dead_lettered_at: r.get("dead_lettered_at"),
                lease_expires_at: r.get("lease_expires_at"),
                created_at: r.get("created_at"),
            })
            .collect())
    }

    pub async fn retry_webhook(
        &self,
        tenant_id: Uuid,
        webhook_id: Uuid,
    ) -> Result<RetryWebhookOutcome, sqlx::Error> {
        let res = sqlx::query(RETRY_WEBHOOK_SQL)
            .bind(webhook_id)
            .bind(tenant_id)
            .execute(&self.pool)
            .await?;
        if res.rows_affected() > 0 {
            return Ok(RetryWebhookOutcome::Requeued);
        }
        let exists = sqlx::query(
            "SELECT w.id FROM webhook_deliveries w
             JOIN projects p ON p.id = w.project_id
             WHERE w.id = $1 AND p.tenant_id = $2",
        )
        .bind(webhook_id)
        .bind(tenant_id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(if exists.is_some() {
            RetryWebhookOutcome::NotRetryable
        } else {
            RetryWebhookOutcome::NotFound
        })
    }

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
    ) -> Result<Option<ProjectRecord>, sqlx::Error> {
        let (reference, fingerprint) = match secret_ref {
            Some((r, f)) => (Some(r), Some(f)),
            None => (None, None),
        };
        let row = sqlx::query(
            "UPDATE projects SET
                webhook_url = CASE WHEN $3 THEN $4 ELSE webhook_url END,
                webhook_secret_ref = COALESCE($5, webhook_secret_ref),
                webhook_secret_fingerprint = COALESCE($6, webhook_secret_fingerprint),
                webhook_secret = NULL
             WHERE id = $1 AND tenant_id = $2
             RETURNING id, tenant_id, name, recipient_address, fee_payer_mode,
                       webhook_url, operator_fee_bps, created_at",
        )
        .bind(project_id)
        .bind(tenant_id)
        .bind(webhook_url.is_some())
        .bind(webhook_url.flatten())
        .bind(reference)
        .bind(fingerprint)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map(|r| ProjectRecord {
            id: r.get("id"),
            tenant_id: r.get("tenant_id"),
            name: r.get("name"),
            recipient_address: r.get("recipient_address"),
            fee_payer_mode: r.get("fee_payer_mode"),
            webhook_url: r.get("webhook_url"),
            operator_fee_bps: r.get("operator_fee_bps"),
            created_at: r.get("created_at"),
        }))
    }
}
