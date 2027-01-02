//! Leased webhook claiming, result recording and dead-letter retry,
//! split from `db.rs` (CONTRACTS.md C16 module-size ratchet).
//! Behaviour unchanged; SQL constants stay in `db.rs`.

use sqlx::Row;
use uuid::Uuid;

use super::records::{execute_affected, fetch_all_mapped, fetch_optional_mapped, row_get};
use super::{
    NodeDb, RetryWebhookOutcome, WebhookDeliveryRecord, WebhookJob, CLAIM_DUE_WEBHOOKS_SQL,
    MARK_WEBHOOK_RESULT_SQL, RETRY_WEBHOOK_SQL,
};

impl NodeDb {
    // -------------------------------------------------------------------------
    // Leased Webhook Claiming / Result / Dead-Letter Retry (P0-5)
    // -------------------------------------------------------------------------

    pub async fn claim_due_webhooks(&self, limit: i64) -> Result<Vec<WebhookJob>, sqlx::Error> {
        fetch_all_mapped(
            &self.pool,
            sqlx::query(CLAIM_DUE_WEBHOOKS_SQL).bind(limit.clamp(1, 50)),
            |r| {
                row_get!(r => WebhookJob {
                    id,
                    event_type,
                    payload,
                    attempts,
                    lease_token,
                    webhook_url,
                    webhook_secret_ref,
                    webhook_secret_fingerprint,
                })
            },
        )
        .await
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
        execute_affected(
            &self.pool,
            sqlx::query(MARK_WEBHOOK_RESULT_SQL)
                .bind(id)
                .bind(lease_token)
                .bind(status)
                .bind(http_status)
                .bind(last_error)
                .bind(delay_secs.to_string()),
        )
        .await
    }

    pub async fn list_webhook_deliveries(
        &self,
        tenant_id: Uuid,
        limit: i64,
    ) -> Result<Vec<WebhookDeliveryRecord>, sqlx::Error> {
        fetch_all_mapped(
            &self.pool,
            sqlx::query(
                "SELECT w.id, w.project_id, w.event_type, w.attempts, w.status,
                    w.last_http_status, w.last_error, w.next_retry_at, w.delivered_at,
                    w.dead_lettered_at, w.lease_expires_at, w.created_at
             FROM webhook_deliveries w
             JOIN projects p ON p.id = w.project_id
             WHERE p.tenant_id = $1
             ORDER BY w.created_at DESC LIMIT $2",
            )
            .bind(tenant_id)
            .bind(limit.clamp(1, 200)),
            |r| {
                row_get!(r => WebhookDeliveryRecord {
                    id,
                    project_id,
                    event_type,
                    attempts,
                    status,
                    last_http_status,
                    last_error,
                    next_retry_at,
                    delivered_at,
                    dead_lettered_at,
                    lease_expires_at,
                    created_at,
                })
            },
        )
        .await
    }

    pub async fn webhook_delivery_project_id(
        &self,
        tenant_id: Uuid,
        webhook_id: Uuid,
    ) -> Result<Option<Uuid>, sqlx::Error> {
        fetch_optional_mapped(
            &self.pool,
            sqlx::query(
                "SELECT w.project_id FROM webhook_deliveries w
             JOIN projects p ON p.id = w.project_id
             WHERE w.id = $1 AND p.tenant_id = $2",
            )
            .bind(webhook_id)
            .bind(tenant_id),
            |r| r.get("project_id"),
        )
        .await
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
