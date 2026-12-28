//! Leased webhook claiming, result recording and dead-letter retry,
//! split from `db.rs` (CONTRACTS.md C16 module-size ratchet).
//! Behaviour unchanged; SQL constants stay in `db.rs`.

use sqlx::Row;
use uuid::Uuid;

use super::{
    NodeDb, RetryWebhookOutcome, WebhookDeliveryRecord, WebhookJob, CLAIM_DUE_WEBHOOKS_SQL,
    MARK_WEBHOOK_RESULT_SQL, RETRY_WEBHOOK_SQL,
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
                webhook_secret_fingerprint: r.get("webhook_secret_fingerprint"),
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

    pub async fn webhook_delivery_project_id(
        &self,
        tenant_id: Uuid,
        webhook_id: Uuid,
    ) -> Result<Option<Uuid>, sqlx::Error> {
        let row = sqlx::query(
            "SELECT w.project_id FROM webhook_deliveries w
             JOIN projects p ON p.id = w.project_id
             WHERE w.id = $1 AND p.tenant_id = $2",
        )
        .bind(webhook_id)
        .bind(tenant_id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map(|r| r.get("project_id")))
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
}
