//! Unified checkout persistence (feature `fiat`, migration
//! 0021): one checkout linking one crypto payment and one fiat
//! invoice, with an exactly-once close.
//!
//! The close is a single conditional UPDATE inside one
//! transaction: the first rail to complete flips `open ->
//! closed`, writes the audit row and inserts the ONE
//! `checkout.complete` webhook delivery in the same commit.
//! A second completion finds the row already closed, records a
//! duplicate row and inserts NO webhook. There is no path that
//! closes twice or webhooks twice, including when both rails
//! race: the conditional update serialises on the row.

use super::records::{execute_ok, fetch_one_get, fetch_optional_mapped, row_get};
use super::{NodeDb, OffsetDateTime, Row, Uuid};

/// One unified checkout row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnifiedCheckoutRecord {
    pub id: Uuid,
    pub tenant_id: Uuid,
    pub project_id: Uuid,
    pub payment_id: Uuid,
    pub fiat_invoice_id: Uuid,
    pub status: String,
    pub closed_via: Option<String>,
    pub closed_by: Option<String>,
    pub closed_at: Option<OffsetDateTime>,
    pub created_at: OffsetDateTime,
}

/// Outcome of one close attempt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UnifiedCloseOutcome {
    /// This attempt closed the checkout; exactly one webhook
    /// delivery was inserted with it.
    Closed(UnifiedCheckoutRecord),
    /// The checkout was already closed by the other rail; this
    /// attempt was recorded as a duplicate and no webhook was
    /// inserted.
    Duplicate {
        /// The checkout as already closed.
        record: UnifiedCheckoutRecord,
        /// The rail that closed it first.
        closed_via: String,
    },
    /// No unified checkout exists for the given key.
    NotFound,
}

const UNIFIED_COLUMNS: &str = "id, tenant_id, project_id, payment_id, fiat_invoice_id, \
    status, closed_via, closed_by, closed_at, created_at";

fn unified_record(row: &sqlx::postgres::PgRow) -> UnifiedCheckoutRecord {
    row_get!(row => UnifiedCheckoutRecord {
        id,
        tenant_id,
        project_id,
        payment_id,
        fiat_invoice_id,
        status,
        closed_via,
        closed_by,
        closed_at,
        created_at,
    })
}

impl NodeDb {
    /// Link one crypto payment and one fiat invoice into one
    /// unified checkout. Both must belong to the tenant; the
    /// fiat invoice must belong to the payment's project or be
    /// operator-scope (project NULL). The unique constraints on
    /// `payment_id` / `fiat_invoice_id` refuse a second checkout
    /// over the same rail invoice.
    pub async fn create_unified_checkout(
        &self,
        tenant_id: Uuid,
        payment_id: Uuid,
        fiat_invoice_id: Uuid,
    ) -> Result<Option<UnifiedCheckoutRecord>, sqlx::Error> {
        fetch_optional_mapped(
            &self.pool,
            sqlx::query(&format!(
                "INSERT INTO unified_checkouts (id, tenant_id, project_id, payment_id, fiat_invoice_id)
             SELECT $1, $2, p.project_id, p.id, f.id
             FROM payments p
             JOIN projects pr ON pr.id = p.project_id AND pr.tenant_id = $2
             JOIN fiat_invoices f ON f.id = $4 AND f.tenant_id = $2
               AND (f.project_id IS NULL OR f.project_id = p.project_id)
             WHERE p.id = $3
             RETURNING {UNIFIED_COLUMNS}"
            ))
            .bind(Uuid::new_v4())
            .bind(tenant_id)
            .bind(payment_id)
            .bind(fiat_invoice_id),
            unified_record,
        )
        .await
    }

    /// One unified checkout by id (the public checkout read:
    /// the id is the capability, like the other checkouts).
    pub async fn get_unified_checkout(
        &self,
        id: Uuid,
    ) -> Result<Option<UnifiedCheckoutRecord>, sqlx::Error> {
        fetch_optional_mapped(
            &self.pool,
            sqlx::query(&format!(
                "SELECT {UNIFIED_COLUMNS} FROM unified_checkouts WHERE id = $1"
            ))
            .bind(id),
            unified_record,
        )
        .await
    }

    /// The unified checkout linked to one fiat invoice, if any.
    pub async fn get_unified_checkout_by_fiat_invoice(
        &self,
        fiat_invoice_id: Uuid,
    ) -> Result<Option<UnifiedCheckoutRecord>, sqlx::Error> {
        fetch_optional_mapped(
            &self.pool,
            sqlx::query(&format!(
                "SELECT {UNIFIED_COLUMNS} FROM unified_checkouts WHERE fiat_invoice_id = $1"
            ))
            .bind(fiat_invoice_id),
            unified_record,
        )
        .await
    }

    /// The unified checkout linked to one crypto payment, if any.
    pub async fn get_unified_checkout_by_payment(
        &self,
        payment_id: Uuid,
    ) -> Result<Option<UnifiedCheckoutRecord>, sqlx::Error> {
        fetch_optional_mapped(
            &self.pool,
            sqlx::query(&format!(
                "SELECT {UNIFIED_COLUMNS} FROM unified_checkouts WHERE payment_id = $1"
            ))
            .bind(payment_id),
            unified_record,
        )
        .await
    }

    /// How many duplicate completions were recorded for one
    /// checkout (operator reconciliation read).
    pub async fn count_unified_duplicates(&self, id: Uuid) -> Result<i64, sqlx::Error> {
        fetch_one_get(
            &self.pool,
            sqlx::query(
                "SELECT COUNT(*) AS n FROM unified_checkout_duplicates
             WHERE unified_checkout_id = $1",
            )
            .bind(id),
            "n",
        )
        .await
    }

    /// Close the checkout linked to a fiat invoice (fiat rail
    /// completion path).
    pub async fn close_unified_checkout_for_fiat_invoice(
        &self,
        fiat_invoice_id: Uuid,
        actor: &str,
    ) -> Result<UnifiedCloseOutcome, sqlx::Error> {
        let Some(found) = self
            .get_unified_checkout_by_fiat_invoice(fiat_invoice_id)
            .await?
        else {
            return Ok(UnifiedCloseOutcome::NotFound);
        };
        self.close_unified_checkout(found.id, "fiat", actor).await
    }

    /// Close the checkout linked to a crypto payment (crypto
    /// rail completion path).
    pub async fn close_unified_checkout_for_payment(
        &self,
        payment_id: Uuid,
        actor: &str,
    ) -> Result<UnifiedCloseOutcome, sqlx::Error> {
        let Some(found) = self.get_unified_checkout_by_payment(payment_id).await? else {
            return Ok(UnifiedCloseOutcome::NotFound);
        };
        self.close_unified_checkout(found.id, "crypto", actor).await
    }

    /// The exactly-once close. See the module documentation.
    pub async fn close_unified_checkout(
        &self,
        id: Uuid,
        via: &str,
        actor: &str,
    ) -> Result<UnifiedCloseOutcome, sqlx::Error> {
        let mut tx = self.pool.begin().await?;
        let row = sqlx::query(&format!(
            "UPDATE unified_checkouts
             SET status = 'closed', closed_via = $2, closed_by = $3,
                 closed_at = now(), updated_at = now()
             WHERE id = $1 AND status = 'open'
             RETURNING {UNIFIED_COLUMNS}"
        ))
        .bind(id)
        .bind(via)
        .bind(actor)
        .fetch_optional(&mut *tx)
        .await?;
        if let Some(row) = row {
            let record = unified_record(&row);
            Self::write_audit_tx(
                &mut tx,
                record.tenant_id,
                "checkout.unified.closed",
                serde_json::json!({
                    "unifiedCheckoutId": record.id,
                    "projectId": record.project_id,
                    "paymentId": record.payment_id,
                    "fiatInvoiceId": record.fiat_invoice_id,
                    "closedVia": via,
                    "actor": actor,
                }),
            )
            .await?;
            execute_ok(
                &mut *tx,
                sqlx::query(
                    "INSERT INTO webhook_deliveries (id, project_id, event_type, payload)
                 VALUES ($1, $2, 'checkout.complete', $3)",
                )
                .bind(Uuid::new_v4())
                .bind(record.project_id)
                .bind(serde_json::json!({
                    "event": "checkout.complete",
                    "unifiedCheckoutId": record.id,
                    "paymentId": record.payment_id,
                    "fiatInvoiceId": record.fiat_invoice_id,
                    "closedVia": via,
                })),
            )
            .await?;
            tx.commit().await?;
            return Ok(UnifiedCloseOutcome::Closed(record));
        }
        // Already closed (or missing): re-read inside the same
        // transaction. A closed row records this attempt as a
        // duplicate — no second close, no second webhook.
        let existing = sqlx::query(&format!(
            "SELECT {UNIFIED_COLUMNS} FROM unified_checkouts WHERE id = $1"
        ))
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?;
        let Some(existing) = existing else {
            tx.rollback().await?;
            return Ok(UnifiedCloseOutcome::NotFound);
        };
        let record = unified_record(&existing);
        let closed_via = record.closed_via.clone().unwrap_or_default();
        execute_ok(
            &mut *tx,
            sqlx::query(
                "INSERT INTO unified_checkout_duplicates (id, unified_checkout_id, via, actor)
             VALUES ($1, $2, $3, $4)",
            )
            .bind(Uuid::new_v4())
            .bind(id)
            .bind(via)
            .bind(actor),
        )
        .await?;
        Self::write_audit_tx(
            &mut tx,
            record.tenant_id,
            "checkout.unified.duplicate_completion",
            serde_json::json!({
                "unifiedCheckoutId": record.id,
                "closedVia": closed_via,
                "duplicateVia": via,
                "actor": actor,
            }),
        )
        .await?;
        tx.commit().await?;
        Ok(UnifiedCloseOutcome::Duplicate { record, closed_via })
    }

    /// Crypto completion hook, called from the confirmation
    /// reconciler's own transaction when a payment completes:
    /// closes the linked unified checkout in the SAME commit as
    /// the payment completion and its `payment.complete`
    /// webhook, so the two can never drift apart. Returns true
    /// when this call closed the checkout.
    pub(crate) async fn close_unified_for_payment_tx(
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        payment_id: Uuid,
        actor: &str,
    ) -> Result<bool, sqlx::Error> {
        let row = sqlx::query(&format!(
            "UPDATE unified_checkouts
             SET status = 'closed', closed_via = 'crypto', closed_by = $2,
                 closed_at = now(), updated_at = now()
             WHERE payment_id = $1 AND status = 'open'
             RETURNING {UNIFIED_COLUMNS}"
        ))
        .bind(payment_id)
        .bind(actor)
        .fetch_optional(&mut **tx)
        .await?;
        let Some(row) = row else {
            // Already closed (the fiat rail won the race) or no
            // unified checkout: record a duplicate when a closed
            // checkout exists for this payment.
            let existing = sqlx::query(
                "SELECT id FROM unified_checkouts WHERE payment_id = $1 AND status = 'closed'",
            )
            .bind(payment_id)
            .fetch_optional(&mut **tx)
            .await?;
            if let Some(existing) = existing {
                let unified_id: Uuid = existing.get("id");
                execute_ok(
                    &mut **tx,
                    sqlx::query(
                        "INSERT INTO unified_checkout_duplicates (id, unified_checkout_id, via, actor)
                     VALUES ($1, $2, 'crypto', $3)",
                    )
                    .bind(Uuid::new_v4())
                    .bind(unified_id)
                    .bind(actor),
                )
                .await?;
            }
            return Ok(false);
        };
        let record = unified_record(&row);
        execute_ok(
            &mut **tx,
            sqlx::query(
                "INSERT INTO webhook_deliveries (id, project_id, event_type, payload)
             VALUES ($1, $2, 'checkout.complete', $3)",
            )
            .bind(Uuid::new_v4())
            .bind(record.project_id)
            .bind(serde_json::json!({
                "event": "checkout.complete",
                "unifiedCheckoutId": record.id,
                "paymentId": record.payment_id,
                "fiatInvoiceId": record.fiat_invoice_id,
                "closedVia": "crypto",
            })),
        )
        .await?;
        Ok(true)
    }
}
