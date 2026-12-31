//! Email outbox persistence (migration 0022): producers enqueue
//! rows; the `SendEmailOutbox` job claims pending rows, sends them
//! and records the outcome on the same row. `last_error` holds a
//! sanitised error category only — never a provider response and
//! never a credential.
//!
//! This persistence layer is compiled in every build: it is pure
//! sqlx and producers (the story U1 password reset among them)
//! enqueue in the default build too. Only the lettre drain
//! (src/email_outbox.rs, feature `email-outbox`) is feature-gated,
//! so a build without the feature queues mail that a later
//! feature-on run sends — rows are never silently dropped.

use super::{NodeDb, OffsetDateTime, Row, Uuid};

/// One queued email.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmailOutboxRecord {
    pub id: Uuid,
    pub template: String,
    pub recipient: String,
    pub params: serde_json::Value,
    pub attempts: i32,
    pub created_at: OffsetDateTime,
}

const OUTBOX_COLUMNS: &str = "id, template, recipient, params, attempts, created_at";

fn outbox_record(row: &sqlx::postgres::PgRow) -> EmailOutboxRecord {
    EmailOutboxRecord {
        id: row.get("id"),
        template: row.get("template"),
        recipient: row.get("recipient"),
        params: row.get("params"),
        attempts: row.get("attempts"),
        created_at: row.get("created_at"),
    }
}

impl NodeDb {
    /// Queue one email for the outbox job. Producers call this
    /// in the same flow that records the event the email is
    /// about; sending is the job's work, never the producer's.
    pub async fn enqueue_email(
        &self,
        template: &str,
        recipient: &str,
        params: serde_json::Value,
    ) -> Result<Uuid, sqlx::Error> {
        let mut tx = self.pool.begin().await?;
        let id = Self::enqueue_email_tx(&mut tx, template, recipient, params).await?;
        tx.commit().await?;
        Ok(id)
    }

    pub(crate) async fn enqueue_email_tx(
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        template: &str,
        recipient: &str,
        params: serde_json::Value,
    ) -> Result<Uuid, sqlx::Error> {
        let id = Uuid::new_v4();
        sqlx::query(
            "INSERT INTO email_outbox (id, template, recipient, params) VALUES ($1, $2, $3, $4)",
        )
        .bind(id)
        .bind(template)
        .bind(recipient)
        .bind(params)
        .execute(&mut **tx)
        .await?;
        Ok(id)
    }

    /// Claim up to `limit` pending rows for one drain run, in
    /// creation order. Claiming increments `attempts` atomically
    /// (the drain query behind the `idx_email_outbox_pending`
    /// index, `FOR UPDATE SKIP LOCKED` so a second worker skips
    /// rows already being sent instead of double-sending).
    pub async fn claim_email_outbox(
        &self,
        limit: i64,
    ) -> Result<Vec<EmailOutboxRecord>, sqlx::Error> {
        let rows = sqlx::query(&format!(
            "UPDATE email_outbox SET attempts = attempts + 1
             WHERE id IN (
                 SELECT id FROM email_outbox
                 WHERE status = 'pending'
                 ORDER BY created_at
                 LIMIT $1
                 FOR UPDATE SKIP LOCKED
             )
             RETURNING {OUTBOX_COLUMNS}"
        ))
        .bind(limit.clamp(1, 100))
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.iter().map(outbox_record).collect())
    }

    /// Mark one row sent. Only a real provider acceptance may
    /// call this; there is no other path into `sent`.
    pub async fn mark_email_sent(&self, id: Uuid) -> Result<(), sqlx::Error> {
        sqlx::query(
            "UPDATE email_outbox SET status = 'sent', sent_at = now(), last_error = NULL
             WHERE id = $1 AND status = 'pending'",
        )
        .bind(id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Record a failed send attempt: the row stays `pending`
    /// for the job machinery's retry, with the sanitised error
    /// category kept for the operator.
    pub async fn mark_email_failed(
        &self,
        id: Uuid,
        error_category: &str,
    ) -> Result<(), sqlx::Error> {
        sqlx::query("UPDATE email_outbox SET last_error = $2 WHERE id = $1 AND status = 'pending'")
            .bind(id)
            .bind(error_category)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Count rows still pending (operator visibility and tests).
    pub async fn count_pending_email(&self) -> Result<i64, sqlx::Error> {
        let row = sqlx::query("SELECT COUNT(*) AS n FROM email_outbox WHERE status = 'pending'")
            .fetch_one(&self.pool)
            .await?;
        Ok(row.get("n"))
    }
}
