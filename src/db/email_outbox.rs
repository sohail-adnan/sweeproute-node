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

use super::records::{execute_ok, fetch_all_mapped, fetch_one_get, row_get};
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

/// One queued email as the outbox viewer reads it (story N7):
/// the delivery state of the row, never its `params`. The
/// params of a `password_reset` row carry the raw reset token,
/// so the viewer query does not select that column at all —
/// there is no code path by which a token can reach the
/// viewer response. The row mapping is sqlx's `FromRow`
/// derive: the field names are the selected column names.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct EmailOutboxViewRecord {
    pub id: Uuid,
    pub template: String,
    pub recipient: String,
    pub status: String,
    pub attempts: i32,
    pub last_error: Option<String>,
    pub created_at: OffsetDateTime,
    pub sent_at: Option<OffsetDateTime>,
}

const OUTBOX_COLUMNS: &str = "id, template, recipient, params, attempts, created_at";

fn outbox_record(row: &sqlx::postgres::PgRow) -> EmailOutboxRecord {
    row_get!(row => EmailOutboxRecord {
        id,
        template,
        recipient,
        params,
        attempts,
        created_at,
    })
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
        execute_ok(
            &mut **tx,
            sqlx::query(
                "INSERT INTO email_outbox (id, template, recipient, params) VALUES ($1, $2, $3, $4)",
            )
            .bind(id)
            .bind(template)
            .bind(recipient)
            .bind(params),
        )
        .await?;
        Ok(id)
    }

    /// Read the newest outbox rows for the operator viewer
    /// (story N7), newest first. The rows carry no tenant
    /// column — the outbox is one queue for the whole node —
    /// so tenancy is enforced at the HTTP layer: only a
    /// session whose Casbin policy grants the operator
    /// settings read in its tenant domain may call this.
    pub async fn list_email_outbox(
        &self,
        limit: i64,
    ) -> Result<Vec<EmailOutboxViewRecord>, sqlx::Error> {
        let capped = limit.clamp(1, 200);
        let rows = sqlx::query_as::<_, EmailOutboxViewRecord>(
            "SELECT id, template, recipient, status, attempts, last_error, created_at, sent_at
             FROM email_outbox ORDER BY created_at DESC LIMIT $1",
        )
        .bind(capped)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows)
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
        fetch_all_mapped(
            &self.pool,
            sqlx::query(&format!(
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
            .bind(limit.clamp(1, 100)),
            outbox_record,
        )
        .await
    }

    /// Mark one row sent. Only a real provider acceptance may
    /// call this; there is no other path into `sent`.
    pub async fn mark_email_sent(&self, id: Uuid) -> Result<(), sqlx::Error> {
        execute_ok(
            &self.pool,
            sqlx::query(
                "UPDATE email_outbox SET status = 'sent', sent_at = now(), last_error = NULL
             WHERE id = $1 AND status = 'pending'",
            )
            .bind(id),
        )
        .await
    }

    /// Record a failed send attempt: the row stays `pending`
    /// for the job machinery's retry, with the sanitised error
    /// category kept for the operator.
    pub async fn mark_email_failed(
        &self,
        id: Uuid,
        error_category: &str,
    ) -> Result<(), sqlx::Error> {
        execute_ok(
            &self.pool,
            sqlx::query(
                "UPDATE email_outbox SET last_error = $2 WHERE id = $1 AND status = 'pending'",
            )
            .bind(id)
            .bind(error_category),
        )
        .await
    }

    /// Count rows still pending (operator visibility and tests).
    pub async fn count_pending_email(&self) -> Result<i64, sqlx::Error> {
        fetch_one_get(
            &self.pool,
            sqlx::query("SELECT COUNT(*) AS n FROM email_outbox WHERE status = 'pending'"),
            "n",
        )
        .await
    }
}
