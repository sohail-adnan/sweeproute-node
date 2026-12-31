//! Native fiat rail persistence (feature `fiat`, migration 0019).
//!
//! Rail accounts and fiat invoices, in two scopes: the operator's
//! own accounts (`project_id` NULL) and each merchant's own
//! accounts (`project_id` set). A merchant account's money lands
//! in the merchant's own bank account; scopes never mix in any
//! read or write here (the `IS NOT DISTINCT FROM` pinning). No
//! bank credentials and no secret values live in these tables: a
//! VPA is a public payment address, and the verification recorded
//! here is an owner attestation (actor + time + method
//! `operator_attestation` or `merchant_attestation`). Automated
//! bank proof (statement import or test-transfer matching) is a
//! later packet; nothing in this file upgrades an attestation
//! into a bank proof.
//!
//! Invoice confirmation is equally explicit: the only transition
//! into `operator_confirmed` is [`NodeDb::confirm_fiat_invoice`],
//! which records the confirming actor and the method
//! (`operator_manual_bank_app` or `merchant_manual_bank_app`) and
//! writes the audit row in the same transaction. Only the account
//! owner can confirm: he is the one who can see the payment in
//! his bank app. A payer-submitted UTR only ever reaches
//! `utr_reported`.
//!
//! Confirmation is gated on the platform fee (C39.E12, extended
//! to every fiat confirmation path by Sohail's decision of
//! 2026-12-30): no caller may confirm until the fee pull naming
//! the invoice is recorded. A payment whose pull cannot be
//! recorded is parked in `fee_owed` by
//! [`NodeDb::mark_fiat_invoice_fee_owed`] — visible, audited,
//! never silently dropped — and confirms from `fee_owed` once
//! the pull succeeds.

use super::{NodeDb, OffsetDateTime, Row, Uuid};

/// One registered operator rail account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FiatRailAccountRecord {
    pub id: Uuid,
    pub tenant_id: Uuid,
    /// None: the operator's own account. Some: a merchant
    /// account owned by that project.
    pub project_id: Option<Uuid>,
    pub rail: String,
    pub vpa: String,
    pub payee_name: String,
    pub verification_status: String,
    pub verification_method: Option<String>,
    pub verified_by: Option<String>,
    pub verified_at: Option<OffsetDateTime>,
    pub created_at: OffsetDateTime,
}

/// One fiat invoice against a rail account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FiatInvoiceRecord {
    pub id: Uuid,
    pub tenant_id: Uuid,
    /// Copied from the rail account at creation (see the
    /// migration note).
    pub project_id: Option<Uuid>,
    pub rail_account_id: Uuid,
    pub external_ref: String,
    pub amount_fiat_minor: i64,
    pub currency: String,
    pub amount_usd_micros: i64,
    pub txn_ref: String,
    pub status: String,
    pub payer_utr: Option<String>,
    pub utr_reported_at: Option<OffsetDateTime>,
    pub confirmation_method: Option<String>,
    pub confirmed_by: Option<String>,
    pub confirmed_at: Option<OffsetDateTime>,
    pub created_at: OffsetDateTime,
}

const RAIL_ACCOUNT_COLUMNS: &str = "id, tenant_id, project_id, rail, vpa, payee_name, \
    verification_status, verification_method, verified_by, verified_at, created_at";

const INVOICE_COLUMNS: &str = "id, tenant_id, project_id, rail_account_id, external_ref, \
    amount_fiat_minor, currency, amount_usd_micros, txn_ref, status, payer_utr, \
    utr_reported_at, confirmation_method, confirmed_by, confirmed_at, created_at";

fn rail_account_record(row: &sqlx::postgres::PgRow) -> FiatRailAccountRecord {
    FiatRailAccountRecord {
        id: row.get("id"),
        tenant_id: row.get("tenant_id"),
        project_id: row.get("project_id"),
        rail: row.get("rail"),
        vpa: row.get("vpa"),
        payee_name: row.get("payee_name"),
        verification_status: row.get("verification_status"),
        verification_method: row.get("verification_method"),
        verified_by: row.get("verified_by"),
        verified_at: row.get("verified_at"),
        created_at: row.get("created_at"),
    }
}

fn invoice_record(row: &sqlx::postgres::PgRow) -> FiatInvoiceRecord {
    FiatInvoiceRecord {
        id: row.get("id"),
        tenant_id: row.get("tenant_id"),
        project_id: row.get("project_id"),
        rail_account_id: row.get("rail_account_id"),
        external_ref: row.get("external_ref"),
        amount_fiat_minor: row.get("amount_fiat_minor"),
        currency: row.get("currency"),
        amount_usd_micros: row.get("amount_usd_micros"),
        txn_ref: row.get("txn_ref"),
        status: row.get("status"),
        payer_utr: row.get("payer_utr"),
        utr_reported_at: row.get("utr_reported_at"),
        confirmation_method: row.get("confirmation_method"),
        confirmed_by: row.get("confirmed_by"),
        confirmed_at: row.get("confirmed_at"),
        created_at: row.get("created_at"),
    }
}

impl NodeDb {
    /// Register one rail account for a tenant. Starts
    /// `unverified`; see [`NodeDb::attest_fiat_rail_account`].
    pub async fn create_fiat_rail_account(
        &self,
        tenant_id: Uuid,
        project_id: Option<Uuid>,
        rail: &str,
        vpa: &str,
        payee_name: &str,
    ) -> Result<FiatRailAccountRecord, sqlx::Error> {
        let row = sqlx::query(&format!(
            "INSERT INTO fiat_rail_accounts (id, tenant_id, project_id, rail, vpa, payee_name)
             VALUES ($1, $2, $3, $4, $5, $6)
             RETURNING {RAIL_ACCOUNT_COLUMNS}"
        ))
        .bind(Uuid::new_v4())
        .bind(tenant_id)
        .bind(project_id)
        .bind(rail)
        .bind(vpa)
        .bind(payee_name)
        .fetch_one(&self.pool)
        .await?;
        Ok(rail_account_record(&row))
    }

    /// List a tenant's rail accounts, newest first.
    pub async fn list_fiat_rail_accounts(
        &self,
        tenant_id: Uuid,
    ) -> Result<Vec<FiatRailAccountRecord>, sqlx::Error> {
        let rows = sqlx::query(&format!(
            "SELECT {RAIL_ACCOUNT_COLUMNS} FROM fiat_rail_accounts
             WHERE tenant_id = $1 ORDER BY created_at DESC"
        ))
        .bind(tenant_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.iter().map(rail_account_record).collect())
    }

    /// One rail account of a tenant, by id.
    pub async fn get_fiat_rail_account(
        &self,
        tenant_id: Uuid,
        account_id: Uuid,
    ) -> Result<Option<FiatRailAccountRecord>, sqlx::Error> {
        let row = sqlx::query(&format!(
            "SELECT {RAIL_ACCOUNT_COLUMNS} FROM fiat_rail_accounts
             WHERE tenant_id = $1 AND id = $2"
        ))
        .bind(tenant_id)
        .bind(account_id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.as_ref().map(rail_account_record))
    }

    /// List rail accounts in one scope of a tenant:
    /// `project_scope = None` lists the operator's own accounts,
    /// `Some(project)` lists that merchant's accounts. The two
    /// scopes never mix.
    pub async fn list_fiat_rail_accounts_scoped(
        &self,
        tenant_id: Uuid,
        project_scope: Option<Uuid>,
    ) -> Result<Vec<FiatRailAccountRecord>, sqlx::Error> {
        let rows = sqlx::query(&format!(
            "SELECT {RAIL_ACCOUNT_COLUMNS} FROM fiat_rail_accounts
             WHERE tenant_id = $1 AND project_id IS NOT DISTINCT FROM $2
             ORDER BY created_at DESC"
        ))
        .bind(tenant_id)
        .bind(project_scope)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.iter().map(rail_account_record).collect())
    }

    /// One rail account inside one scope of a tenant (see
    /// [`NodeDb::list_fiat_rail_accounts_scoped`] for the scope
    /// rule).
    pub async fn get_fiat_rail_account_scoped(
        &self,
        tenant_id: Uuid,
        project_scope: Option<Uuid>,
        account_id: Uuid,
    ) -> Result<Option<FiatRailAccountRecord>, sqlx::Error> {
        let row = sqlx::query(&format!(
            "SELECT {RAIL_ACCOUNT_COLUMNS} FROM fiat_rail_accounts
             WHERE tenant_id = $1 AND id = $2
               AND project_id IS NOT DISTINCT FROM $3"
        ))
        .bind(tenant_id)
        .bind(account_id)
        .bind(project_scope)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.as_ref().map(rail_account_record))
    }

    /// Record the account owner's attestation that a rail
    /// account is his own bank account. `project_scope` pins the
    /// attestation to the owner's scope (operator: `None` with
    /// method `operator_attestation`; merchant: his project with
    /// method `merchant_attestation`), so nobody can attest
    /// another scope's account. This is an attestation, not an
    /// automated bank proof: the row stores the method string
    /// and the acting identity so the distinction survives every
    /// later read. Writes the audit row in the same transaction.
    /// Returns `None` when the account does not exist in the
    /// scope or was already verified.
    pub async fn attest_fiat_rail_account(
        &self,
        tenant_id: Uuid,
        project_scope: Option<Uuid>,
        account_id: Uuid,
        actor: &str,
        method: &str,
    ) -> Result<Option<FiatRailAccountRecord>, sqlx::Error> {
        let mut tx = self.pool.begin().await?;
        let row = sqlx::query(&format!(
            "UPDATE fiat_rail_accounts
             SET verification_status = 'verified',
                 verification_method = $4,
                 verified_by = $3, verified_at = now(), updated_at = now()
             WHERE tenant_id = $1 AND id = $2 AND verification_status = 'unverified'
               AND project_id IS NOT DISTINCT FROM $5
             RETURNING {RAIL_ACCOUNT_COLUMNS}"
        ))
        .bind(tenant_id)
        .bind(account_id)
        .bind(actor)
        .bind(method)
        .bind(project_scope)
        .fetch_optional(&mut *tx)
        .await?;
        let Some(row) = row else {
            tx.rollback().await?;
            return Ok(None);
        };
        let record = rail_account_record(&row);
        Self::write_audit_tx(
            &mut tx,
            tenant_id,
            "fiat.rail_account.attested",
            serde_json::json!({
                "railAccountId": record.id,
                "projectId": record.project_id,
                "rail": record.rail,
                "method": method,
                "actor": actor,
            }),
        )
        .await?;
        tx.commit().await?;
        Ok(Some(record))
    }

    /// Create one fiat invoice against a rail account. The
    /// transaction reference is derived from the new invoice id
    /// (see `crate::fiat::upi::txn_ref_for_invoice`), so it is
    /// unique per invoice and stable across renders.
    pub async fn create_fiat_invoice(
        &self,
        tenant_id: Uuid,
        rail_account_id: Uuid,
        external_ref: &str,
        amount_fiat_minor: i64,
        currency: &str,
        amount_usd_micros: i64,
    ) -> Result<FiatInvoiceRecord, sqlx::Error> {
        let invoice_id = Uuid::new_v4();
        let txn_ref = crate::fiat::upi::txn_ref_for_invoice(invoice_id);
        let mut tx = self.pool.begin().await?;
        let row = sqlx::query(&format!(
            "INSERT INTO fiat_invoices (
                id, tenant_id, project_id, rail_account_id, external_ref,
                amount_fiat_minor, currency, amount_usd_micros, txn_ref
             ) VALUES (
                $1, $2,
                (SELECT project_id FROM fiat_rail_accounts
                 WHERE id = $3 AND tenant_id = $2),
                $3, $4, $5, $6, $7, $8
             )
             RETURNING {INVOICE_COLUMNS}"
        ))
        .bind(invoice_id)
        .bind(tenant_id)
        .bind(rail_account_id)
        .bind(external_ref)
        .bind(amount_fiat_minor)
        .bind(currency)
        .bind(amount_usd_micros)
        .bind(&txn_ref)
        .fetch_one(&mut *tx)
        .await?;
        let record = invoice_record(&row);
        Self::write_audit_tx(
            &mut tx,
            tenant_id,
            "fiat.invoice.created",
            serde_json::json!({
                "fiatInvoiceId": record.id,
                "externalRef": record.external_ref,
                "amountFiatMinor": record.amount_fiat_minor,
                "currency": record.currency,
                "amountUsdMicros": record.amount_usd_micros,
            }),
        )
        .await?;
        tx.commit().await?;
        Ok(record)
    }

    /// One fiat invoice by id, with no tenant scope. This is the
    /// public checkout read: the id is the capability, exactly
    /// like the crypto checkout's payment id.
    pub async fn get_fiat_invoice(
        &self,
        invoice_id: Uuid,
    ) -> Result<Option<FiatInvoiceRecord>, sqlx::Error> {
        let row = sqlx::query(&format!(
            "SELECT {INVOICE_COLUMNS} FROM fiat_invoices WHERE id = $1"
        ))
        .bind(invoice_id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.as_ref().map(invoice_record))
    }

    /// One fiat invoice scoped to its tenant (operator reads).
    pub async fn get_fiat_invoice_for_tenant(
        &self,
        tenant_id: Uuid,
        invoice_id: Uuid,
    ) -> Result<Option<FiatInvoiceRecord>, sqlx::Error> {
        let row = sqlx::query(&format!(
            "SELECT {INVOICE_COLUMNS} FROM fiat_invoices
             WHERE tenant_id = $1 AND id = $2"
        ))
        .bind(tenant_id)
        .bind(invoice_id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.as_ref().map(invoice_record))
    }

    /// One fiat invoice in node scope (operator tenant + all merchant tenants).
    pub async fn get_fiat_invoice_in_node(
        &self,
        operator_tenant_id: Uuid,
        invoice_id: Uuid,
    ) -> Result<Option<FiatInvoiceRecord>, sqlx::Error> {
        let row = sqlx::query(&format!(
            "SELECT {INVOICE_COLUMNS} FROM fiat_invoices
             WHERE id = $1
               AND tenant_id IN (SELECT id FROM tenants WHERE id = $2 OR mode = 'merchant')"
        ))
        .bind(invoice_id)
        .bind(operator_tenant_id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.as_ref().map(invoice_record))
    }

    /// List fiat invoices in node scope (operator tenant + all merchant tenants).
    pub async fn list_fiat_invoices_in_node(
        &self,
        operator_tenant_id: Uuid,
        limit: i64,
    ) -> Result<Vec<FiatInvoiceRecord>, sqlx::Error> {
        let rows = sqlx::query(&format!(
            "SELECT {INVOICE_COLUMNS} FROM fiat_invoices
             WHERE tenant_id IN (SELECT id FROM tenants WHERE id = $1 OR mode = 'merchant')
             ORDER BY created_at DESC LIMIT $2"
        ))
        .bind(operator_tenant_id)
        .bind(limit.clamp(1, 200))
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.iter().map(invoice_record).collect())
    }

    /// List a tenant's fiat invoices, newest first.
    pub async fn list_fiat_invoices(
        &self,
        tenant_id: Uuid,
        limit: i64,
    ) -> Result<Vec<FiatInvoiceRecord>, sqlx::Error> {
        let rows = sqlx::query(&format!(
            "SELECT {INVOICE_COLUMNS} FROM fiat_invoices
             WHERE tenant_id = $1 ORDER BY created_at DESC LIMIT $2"
        ))
        .bind(tenant_id)
        .bind(limit.clamp(1, 200))
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.iter().map(invoice_record).collect())
    }

    /// Record a payer-submitted UTR. Moves the invoice from
    /// `awaiting_payment` to `utr_reported` only: the UTR is the
    /// payer's claim, recorded verbatim for the operator to match
    /// against his bank app. It confirms nothing. Returns `None`
    /// when the invoice is unknown or not awaiting payment.
    pub async fn record_fiat_invoice_utr(
        &self,
        invoice_id: Uuid,
        utr: &str,
    ) -> Result<Option<FiatInvoiceRecord>, sqlx::Error> {
        let row = sqlx::query(&format!(
            "UPDATE fiat_invoices
             SET payer_utr = $2, utr_reported_at = now(), status = 'utr_reported',
                 updated_at = now()
             WHERE id = $1 AND status = 'awaiting_payment'
             RETURNING {INVOICE_COLUMNS}"
        ))
        .bind(invoice_id)
        .bind(utr)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.as_ref().map(invoice_record))
    }

    /// The open (unconfirmed, uncancelled) fiat invoices of
    /// one (tenant, scope): the candidate pool for detection
    /// channel matching (Gmail alerts, packet G3). `fee_owed`
    /// invoices stay in the pool on purpose: their payment
    /// arrived and their alert is still unmatched, so the
    /// next poll cycle re-attempts the fee pull and confirms
    /// them once it succeeds (the fee gate's retry road).
    pub async fn list_open_fiat_invoices(
        &self,
        tenant_id: Uuid,
        project_scope: Option<Uuid>,
    ) -> Result<Vec<FiatInvoiceRecord>, sqlx::Error> {
        let rows = sqlx::query(&format!(
            "SELECT {INVOICE_COLUMNS} FROM fiat_invoices
             WHERE tenant_id = $1 AND project_id IS NOT DISTINCT FROM $2
               AND status IN ('awaiting_payment', 'utr_reported', 'fee_owed')
             ORDER BY created_at ASC"
        ))
        .bind(tenant_id)
        .bind(project_scope)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.iter().map(invoice_record).collect())
    }

    /// Shared plumbing for the scoped invoice transitions:
    /// run the caller's bound UPDATE ... RETURNING in a fresh
    /// transaction; when it matched a row, write the audit
    /// row (details built from the updated record) in the
    /// same transaction and commit; when it matched nothing,
    /// roll back and return `None` with nothing written.
    async fn transition_fiat_invoice(
        &self,
        tenant_id: Uuid,
        update: sqlx::query::Query<'_, sqlx::Postgres, sqlx::postgres::PgArguments>,
        audit_action: &str,
        audit_details: impl FnOnce(&FiatInvoiceRecord) -> serde_json::Value,
    ) -> Result<Option<FiatInvoiceRecord>, sqlx::Error> {
        let mut tx = self.pool.begin().await?;
        let row = update.fetch_optional(&mut *tx).await?;
        let Some(row) = row else {
            tx.rollback().await?;
            return Ok(None);
        };
        let record = invoice_record(&row);
        Self::write_audit_tx(&mut tx, tenant_id, audit_action, audit_details(&record)).await?;
        tx.commit().await?;
        Ok(Some(record))
    }

    /// Confirm a fiat invoice by the account owner's action:
    /// the owner (operator for his own invoices, merchant for a
    /// merchant invoice) checked his own bank app, saw the
    /// payment, and confirmed. `project_scope` pins the
    /// confirmation to the owner's scope, so an operator cannot
    /// confirm a merchant's invoice (he cannot see the
    /// merchant's bank account) and a merchant cannot confirm
    /// another merchant's. Records actor, time and the method
    /// (`operator_manual_bank_app` or `merchant_manual_bank_app`),
    /// and writes the audit row in the same transaction. This is
    /// the only path into `operator_confirmed`. An invoice
    /// parked in `fee_owed` confirms from there once its fee
    /// pull stands recorded (the fee gate runs before this
    /// call on every gated path). Returns `None` when the
    /// invoice is unknown in the scope or already in a
    /// terminal state.
    pub async fn confirm_fiat_invoice(
        &self,
        tenant_id: Uuid,
        project_scope: Option<Uuid>,
        invoice_id: Uuid,
        actor: &str,
        method: &str,
        audit_action: &str,
    ) -> Result<Option<FiatInvoiceRecord>, sqlx::Error> {
        let sql = format!(
            "UPDATE fiat_invoices
             SET status = 'operator_confirmed',
                 confirmation_method = $4,
                 confirmed_by = $3, confirmed_at = now(), updated_at = now()
             WHERE tenant_id = $1 AND id = $2
               AND project_id IS NOT DISTINCT FROM $5
               AND status IN ('awaiting_payment', 'utr_reported', 'fee_owed')
             RETURNING {INVOICE_COLUMNS}"
        );
        let update = sqlx::query(&sql)
            .bind(tenant_id)
            .bind(invoice_id)
            .bind(actor)
            .bind(method)
            .bind(project_scope);
        self.transition_fiat_invoice(tenant_id, update, audit_action, |record| {
            serde_json::json!({
                "fiatInvoiceId": record.id,
                "projectId": record.project_id,
                "externalRef": record.external_ref,
                "method": method,
                "actor": actor,
                "payerUtr": record.payer_utr,
            })
        })
        .await
    }

    /// Park an open invoice in `fee_owed`: its payment has
    /// arrived (a confirmation was attempted) but the platform
    /// fee pull naming it could not be recorded, so it must
    /// not confirm (the hard fee rule, C39.E12 as extended
    /// 2026-12-30). The transition and the audit row
    /// (`fiat.fee_pull_failed`, with the reason) commit in one
    /// transaction. Only the transition audits: an invoice
    /// already in `fee_owed` returns `None` and writes nothing,
    /// so repeated failed retries never spam the audit log.
    /// The invoice stays fully visible in every read while it
    /// waits; it confirms from `fee_owed` through
    /// [`NodeDb::confirm_fiat_invoice`] once the pull succeeds.
    /// Returns `None` when the invoice is unknown in the scope
    /// or not in an open state.
    pub async fn mark_fiat_invoice_fee_owed(
        &self,
        tenant_id: Uuid,
        project_scope: Option<Uuid>,
        invoice_id: Uuid,
        actor: &str,
        reason: &str,
    ) -> Result<Option<FiatInvoiceRecord>, sqlx::Error> {
        let sql = format!(
            "UPDATE fiat_invoices
             SET status = 'fee_owed', updated_at = now()
             WHERE tenant_id = $1 AND id = $2
               AND project_id IS NOT DISTINCT FROM $3
               AND status IN ('awaiting_payment', 'utr_reported')
             RETURNING {INVOICE_COLUMNS}"
        );
        let update = sqlx::query(&sql)
            .bind(tenant_id)
            .bind(invoice_id)
            .bind(project_scope);
        self.transition_fiat_invoice(tenant_id, update, "fiat.fee_pull_failed", |record| {
            serde_json::json!({
                "fiatInvoiceId": record.id,
                "projectId": record.project_id,
                "externalRef": record.external_ref,
                "actor": actor,
                "reason": reason,
            })
        })
        .await
    }

    /// One fiat invoice inside one scope of a tenant (see
    /// [`NodeDb::list_fiat_rail_accounts_scoped`] for the scope
    /// rule). Merchant reads use this; the tenant-wide read
    /// above is the operator's oversight view.
    pub async fn get_fiat_invoice_scoped(
        &self,
        tenant_id: Uuid,
        project_scope: Option<Uuid>,
        invoice_id: Uuid,
    ) -> Result<Option<FiatInvoiceRecord>, sqlx::Error> {
        let row = sqlx::query(&format!(
            "SELECT {INVOICE_COLUMNS} FROM fiat_invoices
             WHERE tenant_id = $1 AND id = $2
               AND project_id IS NOT DISTINCT FROM $3"
        ))
        .bind(tenant_id)
        .bind(invoice_id)
        .bind(project_scope)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.as_ref().map(invoice_record))
    }

    /// List fiat invoices in one scope of a tenant, newest
    /// first.
    pub async fn list_fiat_invoices_scoped(
        &self,
        tenant_id: Uuid,
        project_scope: Option<Uuid>,
        limit: i64,
    ) -> Result<Vec<FiatInvoiceRecord>, sqlx::Error> {
        let rows = sqlx::query(&format!(
            "SELECT {INVOICE_COLUMNS} FROM fiat_invoices
             WHERE tenant_id = $1 AND project_id IS NOT DISTINCT FROM $2
             ORDER BY created_at DESC LIMIT $3"
        ))
        .bind(tenant_id)
        .bind(project_scope)
        .bind(limit.clamp(1, 200))
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.iter().map(invoice_record).collect())
    }

    /// Cancel a fiat invoice that is still open, inside the
    /// owner's scope (same pinning as confirmation). Terminal
    /// states (`operator_confirmed`, `cancelled`) cannot be
    /// cancelled.
    pub async fn cancel_fiat_invoice(
        &self,
        tenant_id: Uuid,
        project_scope: Option<Uuid>,
        invoice_id: Uuid,
        actor: &str,
    ) -> Result<Option<FiatInvoiceRecord>, sqlx::Error> {
        let mut tx = self.pool.begin().await?;
        let row = sqlx::query(&format!(
            "UPDATE fiat_invoices
             SET status = 'cancelled', updated_at = now()
             WHERE tenant_id = $1 AND id = $2
               AND project_id IS NOT DISTINCT FROM $4
               AND status IN ('awaiting_payment', 'utr_reported')
             RETURNING {INVOICE_COLUMNS}"
        ))
        .bind(tenant_id)
        .bind(invoice_id)
        .bind(actor)
        .bind(project_scope)
        .fetch_optional(&mut *tx)
        .await?;
        let Some(row) = row else {
            tx.rollback().await?;
            return Ok(None);
        };
        let record = invoice_record(&row);
        Self::write_audit_tx(
            &mut tx,
            tenant_id,
            "fiat.invoice.cancelled",
            serde_json::json!({
                "fiatInvoiceId": record.id,
                "externalRef": record.external_ref,
                "actor": actor,
            }),
        )
        .await?;
        tx.commit().await?;
        Ok(Some(record))
    }
}
