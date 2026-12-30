//! Whop fiat-gateway persistence (feature `fiat-whop`,
//! migration 0028, CONTRACTS C39).
//!
//! One connection per merchant project (the merchant's OWN
//! Whop account; credentials are `secret://` references only),
//! one session per unified-checkout payment attempt, one row
//! per verified webhook delivery (the dedupe anchor), and the
//! refund/dispute ledger. Every read that serves a merchant
//! route is scoped by project; tenant-wide reads exist only
//! for the operator's read-only oversight. Status writes are
//! conditional updates — a stale writer cannot move a session
//! backwards.

use serde_json::json;

use super::{NodeDb, OffsetDateTime, Row, Uuid};

#[derive(Debug, Clone)]
pub struct WhopConnectionRecord {
    pub id: Uuid,
    pub tenant_id: Uuid,
    pub project_id: Uuid,
    pub account_id: String,
    pub api_key_ref: String,
    pub webhook_secret_ref: String,
    pub category: String,
    pub category_note: Option<String>,
    pub status: String,
    pub terms_version: i32,
    pub terms_acknowledged_at: OffsetDateTime,
    pub created_at: OffsetDateTime,
}

#[derive(Debug, Clone)]
pub struct WhopSessionRecord {
    pub id: Uuid,
    pub tenant_id: Uuid,
    pub project_id: Uuid,
    pub connection_id: Uuid,
    pub unified_checkout_id: Uuid,
    pub fiat_invoice_id: Uuid,
    pub checkout_configuration_id: Option<String>,
    pub whop_payment_id: Option<String>,
    pub amount_minor: i64,
    pub currency: String,
    pub purchase_url: Option<String>,
    pub status: String,
    pub created_at: OffsetDateTime,
}

#[derive(Debug, Clone)]
pub struct WhopLedgerRecord {
    pub id: Uuid,
    pub tenant_id: Uuid,
    pub project_id: Uuid,
    pub session_id: Option<Uuid>,
    pub kind: String,
    pub provider_object_id: Option<String>,
    pub amount_minor: Option<i64>,
    pub currency: Option<String>,
    pub dispute_status: Option<String>,
    pub origin: String,
    pub idempotency_key: Option<String>,
    pub detail: Option<String>,
    pub created_at: OffsetDateTime,
}

/// One recorded Whop payout receipt (migration 0030,
/// CONTRACTS C44): a watcher-observed inbound USDC transfer
/// to the provisioned wallet of a project with a Whop
/// connection. Informational money truth only — a receipt
/// confirms no invoice, closes no checkout and is never
/// reconciled against individual invoices.
#[derive(Debug, Clone)]
pub struct WhopPayoutReceiptRecord {
    pub id: Uuid,
    pub connection_id: Uuid,
    pub project_id: Uuid,
    pub tenant_id: Uuid,
    pub tx_hash: String,
    pub log_index: i32,
    pub amount_minor: i64,
    pub asset: String,
    pub network: String,
    pub from_address: String,
    pub to_address: String,
    pub created_at: OffsetDateTime,
}

/// The fields of one payout receipt insert, grouped like
/// [`WhopLedgerInsert`]. The amount is the on-chain amount
/// exactly as observed, never adjusted to any invoice or
/// balance figure.
pub struct WhopPayoutReceiptInsert {
    pub connection_id: Uuid,
    pub project_id: Uuid,
    pub tenant_id: Uuid,
    pub tx_hash: String,
    pub log_index: i32,
    pub amount_minor: i64,
    pub from_address: String,
    pub to_address: String,
}

/// The fields of one ledger insert, grouped so call sites stay
/// readable (a refund and a dispute carry different subsets).
pub struct WhopLedgerInsert {
    pub tenant_id: Uuid,
    pub project_id: Uuid,
    pub session_id: Option<Uuid>,
    pub kind: &'static str,
    pub provider_object_id: Option<String>,
    pub amount_minor: Option<i64>,
    pub currency: Option<String>,
    pub dispute_status: Option<String>,
    pub origin: &'static str,
    pub idempotency_key: Option<String>,
    pub detail: Option<String>,
}

const CONNECTION_COLUMNS: &str = "id, tenant_id, project_id, account_id, api_key_ref, \
    webhook_secret_ref, category, category_note, status, terms_version, \
    terms_acknowledged_at, created_at";

const SESSION_COLUMNS: &str = "id, tenant_id, project_id, connection_id, \
    unified_checkout_id, fiat_invoice_id, checkout_configuration_id, \
    whop_payment_id, amount_minor, currency, purchase_url, status, created_at";

const LEDGER_COLUMNS: &str = "id, tenant_id, project_id, session_id, kind, \
    provider_object_id, amount_minor, currency, dispute_status, origin, \
    idempotency_key, detail, created_at";

const RECEIPT_COLUMNS: &str = "id, connection_id, project_id, tenant_id, tx_hash, \
    log_index, amount_minor, asset, network, from_address, to_address, created_at";

fn connection_record(row: &sqlx::postgres::PgRow) -> WhopConnectionRecord {
    WhopConnectionRecord {
        id: row.get("id"),
        tenant_id: row.get("tenant_id"),
        project_id: row.get("project_id"),
        account_id: row.get("account_id"),
        api_key_ref: row.get("api_key_ref"),
        webhook_secret_ref: row.get("webhook_secret_ref"),
        category: row.get("category"),
        category_note: row.get("category_note"),
        status: row.get("status"),
        terms_version: row.get("terms_version"),
        terms_acknowledged_at: row.get("terms_acknowledged_at"),
        created_at: row.get("created_at"),
    }
}

fn session_record(row: &sqlx::postgres::PgRow) -> WhopSessionRecord {
    WhopSessionRecord {
        id: row.get("id"),
        tenant_id: row.get("tenant_id"),
        project_id: row.get("project_id"),
        connection_id: row.get("connection_id"),
        unified_checkout_id: row.get("unified_checkout_id"),
        fiat_invoice_id: row.get("fiat_invoice_id"),
        checkout_configuration_id: row.get("checkout_configuration_id"),
        whop_payment_id: row.get("whop_payment_id"),
        amount_minor: row.get("amount_minor"),
        currency: row.get("currency"),
        purchase_url: row.get("purchase_url"),
        status: row.get("status"),
        created_at: row.get("created_at"),
    }
}

fn ledger_record(row: &sqlx::postgres::PgRow) -> WhopLedgerRecord {
    WhopLedgerRecord {
        id: row.get("id"),
        tenant_id: row.get("tenant_id"),
        project_id: row.get("project_id"),
        session_id: row.get("session_id"),
        kind: row.get("kind"),
        provider_object_id: row.get("provider_object_id"),
        amount_minor: row.get("amount_minor"),
        currency: row.get("currency"),
        dispute_status: row.get("dispute_status"),
        origin: row.get("origin"),
        idempotency_key: row.get("idempotency_key"),
        detail: row.get("detail"),
        created_at: row.get("created_at"),
    }
}

fn receipt_record(row: &sqlx::postgres::PgRow) -> WhopPayoutReceiptRecord {
    WhopPayoutReceiptRecord {
        id: row.get("id"),
        connection_id: row.get("connection_id"),
        project_id: row.get("project_id"),
        tenant_id: row.get("tenant_id"),
        tx_hash: row.get("tx_hash"),
        log_index: row.get("log_index"),
        amount_minor: row.get("amount_minor"),
        asset: row.get("asset"),
        network: row.get("network"),
        from_address: row.get("from_address"),
        to_address: row.get("to_address"),
        created_at: row.get("created_at"),
    }
}

fn is_unique_violation(error: &sqlx::Error) -> bool {
    error
        .as_database_error()
        .and_then(|db| db.code())
        .is_some_and(|code| code == "23505")
}

impl NodeDb {
    /// Connect (or reconnect) a project to the merchant's Whop
    /// account. One row per project: a reconnect replaces the
    /// account, the credential references and the terms
    /// acknowledgement, and reactivates the connection.
    #[allow(clippy::too_many_arguments)]
    pub async fn upsert_whop_connection(
        &self,
        tenant_id: Uuid,
        project_id: Uuid,
        account_id: &str,
        api_key_ref: &str,
        webhook_secret_ref: &str,
        category: &str,
        category_note: Option<&str>,
        terms_version: i32,
    ) -> Result<WhopConnectionRecord, sqlx::Error> {
        let row = sqlx::query(&format!(
            "INSERT INTO whop_connections
                (id, tenant_id, project_id, account_id, api_key_ref,
                 webhook_secret_ref, category, category_note, status,
                 terms_version, terms_acknowledged_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, 'active', $9, now())
             ON CONFLICT (project_id) DO UPDATE SET
                tenant_id = EXCLUDED.tenant_id,
                account_id = EXCLUDED.account_id,
                api_key_ref = EXCLUDED.api_key_ref,
                webhook_secret_ref = EXCLUDED.webhook_secret_ref,
                category = EXCLUDED.category,
                category_note = EXCLUDED.category_note,
                status = 'active',
                terms_version = EXCLUDED.terms_version,
                terms_acknowledged_at = now(),
                updated_at = now()
             RETURNING {CONNECTION_COLUMNS}"
        ))
        .bind(Uuid::new_v4())
        .bind(tenant_id)
        .bind(project_id)
        .bind(account_id)
        .bind(api_key_ref)
        .bind(webhook_secret_ref)
        .bind(category)
        .bind(category_note)
        .bind(terms_version)
        .fetch_one(&self.pool)
        .await?;
        Ok(connection_record(&row))
    }

    pub async fn get_whop_connection(
        &self,
        connection_id: Uuid,
    ) -> Result<Option<WhopConnectionRecord>, sqlx::Error> {
        let row = sqlx::query(&format!(
            "SELECT {CONNECTION_COLUMNS} FROM whop_connections WHERE id = $1"
        ))
        .bind(connection_id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.as_ref().map(connection_record))
    }

    pub async fn get_whop_connection_for_project(
        &self,
        project_id: Uuid,
    ) -> Result<Option<WhopConnectionRecord>, sqlx::Error> {
        let row = sqlx::query(&format!(
            "SELECT {CONNECTION_COLUMNS} FROM whop_connections WHERE project_id = $1"
        ))
        .bind(project_id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.as_ref().map(connection_record))
    }

    /// Tenant-wide connection list for the operator's read-only
    /// oversight. Never carries secret values — the table holds
    /// references only.
    pub async fn list_whop_connections_for_tenant(
        &self,
        tenant_id: Uuid,
        limit: i64,
    ) -> Result<Vec<WhopConnectionRecord>, sqlx::Error> {
        let rows = sqlx::query(&format!(
            "SELECT {CONNECTION_COLUMNS} FROM whop_connections
             WHERE tenant_id = $1 ORDER BY created_at DESC LIMIT $2"
        ))
        .bind(tenant_id)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.iter().map(connection_record).collect())
    }

    /// Disconnect: future sessions are refused; sessions already
    /// open keep receiving webhooks until they terminate.
    pub async fn disconnect_whop_connection(
        &self,
        tenant_id: Uuid,
        project_id: Uuid,
    ) -> Result<bool, sqlx::Error> {
        let result = sqlx::query(
            "UPDATE whop_connections SET status = 'disconnected', updated_at = now()
             WHERE tenant_id = $1 AND project_id = $2 AND status = 'active'",
        )
        .bind(tenant_id)
        .bind(project_id)
        .execute(&self.pool)
        .await?;
        Ok(result.rows_affected() > 0)
    }

    /// Insert one session. Returns `None` when a live session
    /// already exists for the checkout (the partial unique
    /// index refused the insert) — the caller returns the live
    /// one instead of paying twice.
    #[allow(clippy::too_many_arguments)]
    pub async fn create_whop_session(
        &self,
        tenant_id: Uuid,
        project_id: Uuid,
        connection_id: Uuid,
        unified_checkout_id: Uuid,
        fiat_invoice_id: Uuid,
        amount_minor: i64,
        currency: &str,
    ) -> Result<Option<WhopSessionRecord>, sqlx::Error> {
        let inserted = sqlx::query(&format!(
            "INSERT INTO whop_sessions
                (id, tenant_id, project_id, connection_id, unified_checkout_id,
                 fiat_invoice_id, amount_minor, currency)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
             RETURNING {SESSION_COLUMNS}"
        ))
        .bind(Uuid::new_v4())
        .bind(tenant_id)
        .bind(project_id)
        .bind(connection_id)
        .bind(unified_checkout_id)
        .bind(fiat_invoice_id)
        .bind(amount_minor)
        .bind(currency)
        .fetch_optional(&self.pool)
        .await;
        match inserted {
            Ok(row) => Ok(row.as_ref().map(session_record)),
            Err(error) if is_unique_violation(&error) => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub async fn get_whop_session(
        &self,
        session_id: Uuid,
    ) -> Result<Option<WhopSessionRecord>, sqlx::Error> {
        let row = sqlx::query(&format!(
            "SELECT {SESSION_COLUMNS} FROM whop_sessions WHERE id = $1"
        ))
        .bind(session_id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.as_ref().map(session_record))
    }

    pub async fn get_whop_session_for_project(
        &self,
        project_id: Uuid,
        session_id: Uuid,
    ) -> Result<Option<WhopSessionRecord>, sqlx::Error> {
        let row = sqlx::query(&format!(
            "SELECT {SESSION_COLUMNS} FROM whop_sessions
             WHERE project_id = $1 AND id = $2"
        ))
        .bind(project_id)
        .bind(session_id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.as_ref().map(session_record))
    }

    /// The live (created/pending/fee-owed) session for one
    /// checkout, if any — the idempotent-create read. A
    /// fee-owed session is live: the customer has paid at
    /// Whop, so no second session may be created for the
    /// same checkout (C39.E12).
    pub async fn get_live_whop_session_for_checkout(
        &self,
        unified_checkout_id: Uuid,
    ) -> Result<Option<WhopSessionRecord>, sqlx::Error> {
        let row = sqlx::query(&format!(
            "SELECT {SESSION_COLUMNS} FROM whop_sessions
             WHERE unified_checkout_id = $1 AND status IN ('created', 'pending', 'fee_owed')
             ORDER BY created_at DESC LIMIT 1"
        ))
        .bind(unified_checkout_id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.as_ref().map(session_record))
    }

    pub async fn list_whop_sessions_for_project(
        &self,
        project_id: Uuid,
        limit: i64,
    ) -> Result<Vec<WhopSessionRecord>, sqlx::Error> {
        let rows = sqlx::query(&format!(
            "SELECT {SESSION_COLUMNS} FROM whop_sessions
             WHERE project_id = $1 ORDER BY created_at DESC LIMIT $2"
        ))
        .bind(project_id)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.iter().map(session_record).collect())
    }

    /// Record the provider's checkout configuration on a fresh
    /// session. Conditional on `created`: a session that already
    /// moved on is never rewritten.
    pub async fn set_whop_session_checkout(
        &self,
        session_id: Uuid,
        configuration_id: &str,
        purchase_url: &str,
    ) -> Result<bool, sqlx::Error> {
        let result = sqlx::query(
            "UPDATE whop_sessions
             SET checkout_configuration_id = $2, purchase_url = $3, updated_at = now()
             WHERE id = $1 AND status = 'created'",
        )
        .bind(session_id)
        .bind(configuration_id)
        .bind(purchase_url)
        .execute(&self.pool)
        .await?;
        Ok(result.rows_affected() > 0)
    }

    /// Record the Whop payment id the first time a webhook
    /// names it. Never overwrites a different recorded id.
    pub async fn set_whop_session_payment_id(
        &self,
        session_id: Uuid,
        payment_id: &str,
    ) -> Result<(), sqlx::Error> {
        sqlx::query(
            "UPDATE whop_sessions SET whop_payment_id = $2, updated_at = now()
             WHERE id = $1 AND whop_payment_id IS NULL",
        )
        .bind(session_id)
        .bind(payment_id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Conditional status move: succeeds only from one of the
    /// named states, so concurrent or replayed events cannot
    /// move a session backwards.
    pub async fn update_whop_session_status(
        &self,
        session_id: Uuid,
        from: &[&str],
        to: &str,
    ) -> Result<bool, sqlx::Error> {
        let result = sqlx::query(
            "UPDATE whop_sessions SET status = $3, updated_at = now()
             WHERE id = $1 AND status = ANY($2)",
        )
        .bind(session_id)
        .bind(from)
        .bind(to)
        .execute(&self.pool)
        .await?;
        Ok(result.rows_affected() > 0)
    }

    /// Record one verified webhook delivery. `false` means the
    /// (connection, webhook-id) pair was already recorded — a
    /// redelivery, which the caller acknowledges without
    /// re-applying.
    pub async fn record_whop_webhook_event(
        &self,
        connection_id: Uuid,
        webhook_id: &str,
        event_type: &str,
        body_sha256: &str,
        outcome: &str,
    ) -> Result<bool, sqlx::Error> {
        let result = sqlx::query(
            "INSERT INTO whop_webhook_events
                (id, connection_id, webhook_id, event_type, body_sha256, outcome)
             VALUES ($1, $2, $3, $4, $5, $6)
             ON CONFLICT (connection_id, webhook_id) DO NOTHING",
        )
        .bind(Uuid::new_v4())
        .bind(connection_id)
        .bind(webhook_id)
        .bind(event_type)
        .bind(body_sha256)
        .bind(outcome)
        .execute(&self.pool)
        .await?;
        Ok(result.rows_affected() > 0)
    }

    /// Release one delivery claim (the webhook handler does
    /// this when applying failed, so Whop's retry can claim
    /// and re-apply the delivery).
    pub async fn delete_whop_webhook_event(
        &self,
        connection_id: Uuid,
        webhook_id: &str,
    ) -> Result<(), sqlx::Error> {
        sqlx::query(
            "DELETE FROM whop_webhook_events
             WHERE connection_id = $1 AND webhook_id = $2",
        )
        .bind(connection_id)
        .bind(webhook_id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn insert_whop_ledger_event(
        &self,
        insert: &WhopLedgerInsert,
    ) -> Result<Uuid, sqlx::Error> {
        let id = Uuid::new_v4();
        sqlx::query(
            "INSERT INTO whop_ledger_events
                (id, tenant_id, project_id, session_id, kind, provider_object_id,
                 amount_minor, currency, dispute_status, origin, idempotency_key, detail)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)",
        )
        .bind(id)
        .bind(insert.tenant_id)
        .bind(insert.project_id)
        .bind(insert.session_id)
        .bind(insert.kind)
        .bind(&insert.provider_object_id)
        .bind(insert.amount_minor)
        .bind(&insert.currency)
        .bind(&insert.dispute_status)
        .bind(insert.origin)
        .bind(&insert.idempotency_key)
        .bind(&insert.detail)
        .execute(&self.pool)
        .await?;
        Ok(id)
    }

    pub async fn list_whop_ledger_for_project(
        &self,
        project_id: Uuid,
        limit: i64,
    ) -> Result<Vec<WhopLedgerRecord>, sqlx::Error> {
        let rows = sqlx::query(&format!(
            "SELECT {LEDGER_COLUMNS} FROM whop_ledger_events
             WHERE project_id = $1 ORDER BY created_at DESC LIMIT $2"
        ))
        .bind(project_id)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.iter().map(ledger_record).collect())
    }

    /// Every project that holds a Whop connection, any
    /// status. The watcher's watched-address set reads this
    /// so a payout target stays watched (and its receipts
    /// keep recording) after a disconnect — money truth
    /// keeps flowing to the wallet either way (C44).
    pub async fn list_whop_connection_project_ids(&self) -> Result<Vec<Uuid>, sqlx::Error> {
        let rows = sqlx::query("SELECT project_id FROM whop_connections")
            .fetch_all(&self.pool)
            .await?;
        Ok(rows.iter().map(|row| row.get("project_id")).collect())
    }

    /// Record one payout receipt. Insert-or-ignore on the
    /// (tx_hash, log_index) unique pair: a watcher rescan
    /// re-reporting the same transfer inserts nothing, and
    /// `false` tells the caller the receipt already existed.
    /// Recording observes only — it touches no session, no
    /// invoice and no checkout.
    pub async fn insert_payout_receipt(
        &self,
        insert: &WhopPayoutReceiptInsert,
    ) -> Result<bool, sqlx::Error> {
        let result = sqlx::query(
            "INSERT INTO whop_payout_receipts
                (id, connection_id, project_id, tenant_id, tx_hash, log_index,
                 amount_minor, from_address, to_address)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
             ON CONFLICT (tx_hash, log_index) DO NOTHING",
        )
        .bind(Uuid::new_v4())
        .bind(insert.connection_id)
        .bind(insert.project_id)
        .bind(insert.tenant_id)
        .bind(&insert.tx_hash)
        .bind(insert.log_index)
        .bind(insert.amount_minor)
        .bind(&insert.from_address)
        .bind(&insert.to_address)
        .execute(&self.pool)
        .await?;
        Ok(result.rows_affected() > 0)
    }

    /// Remove one payout receipt whose transfer a reorg
    /// unwound (the watcher reports it `removed`). A receipt
    /// records what is on-chain now; a transfer that is no
    /// longer on-chain leaves no receipt behind.
    pub async fn delete_payout_receipt(
        &self,
        tx_hash: &str,
        log_index: i32,
    ) -> Result<(), sqlx::Error> {
        sqlx::query("DELETE FROM whop_payout_receipts WHERE tx_hash = $1 AND log_index = $2")
            .bind(tx_hash)
            .bind(log_index)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// One connection's payout receipts, newest first — the
    /// merchant's Whop page list and the operator's read-only
    /// per-connection read.
    pub async fn list_payout_receipts(
        &self,
        connection_id: Uuid,
        limit: i64,
    ) -> Result<Vec<WhopPayoutReceiptRecord>, sqlx::Error> {
        let rows = sqlx::query(&format!(
            "SELECT {RECEIPT_COLUMNS} FROM whop_payout_receipts
             WHERE connection_id = $1 ORDER BY created_at DESC LIMIT $2"
        ))
        .bind(connection_id)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.iter().map(receipt_record).collect())
    }

    /// Cumulative refunded minor units recorded for a session
    /// (ledger rows carrying an amount; provider rows carry
    /// Whop's reported per-refund amount, merchant rows the
    /// requested/confirmed amounts — see the handler rules).
    pub async fn sum_whop_refunds_minor(&self, session_id: Uuid) -> Result<i64, sqlx::Error> {
        let row = sqlx::query(
            "SELECT COALESCE(SUM(amount_minor), 0)::BIGINT AS total
             FROM whop_ledger_events
             WHERE session_id = $1 AND kind = 'refund' AND amount_minor IS NOT NULL",
        )
        .bind(session_id)
        .fetch_one(&self.pool)
        .await?;
        Ok(row.get("total"))
    }
}

/// The JSON view of one connection for API responses. Secret
/// REFERENCES are shown (they are pointers, not values);
/// nothing in the row is a secret value.
pub fn connection_json(record: &WhopConnectionRecord) -> serde_json::Value {
    json!({
        "id": record.id,
        "projectId": record.project_id,
        "accountId": record.account_id,
        "apiKeyRef": record.api_key_ref,
        "webhookSecretRef": record.webhook_secret_ref,
        "category": record.category,
        "categoryNote": record.category_note,
        "status": record.status,
        "termsVersion": record.terms_version,
        "termsAcknowledgedAt": record.terms_acknowledged_at.to_string(),
        "createdAt": record.created_at.to_string(),
    })
}

/// The JSON view of one session for API responses.
pub fn session_json(record: &WhopSessionRecord) -> serde_json::Value {
    json!({
        "id": record.id,
        "projectId": record.project_id,
        "connectionId": record.connection_id,
        "unifiedCheckoutId": record.unified_checkout_id,
        "fiatInvoiceId": record.fiat_invoice_id,
        "checkoutConfigurationId": record.checkout_configuration_id,
        "whopPaymentId": record.whop_payment_id,
        "amountMinor": record.amount_minor,
        "currency": record.currency,
        "purchaseUrl": record.purchase_url,
        "status": record.status,
        "createdAt": record.created_at.to_string(),
    })
}

/// The JSON view of one payout receipt for API responses.
/// `amountMinor` is the amount that arrived on-chain, in
/// USDC minor units, exactly as observed — never an invoice
/// or balance figure.
pub fn payout_receipt_json(record: &WhopPayoutReceiptRecord) -> serde_json::Value {
    json!({
        "id": record.id,
        "connectionId": record.connection_id,
        "projectId": record.project_id,
        "txHash": record.tx_hash,
        "logIndex": record.log_index,
        "amountMinor": record.amount_minor,
        "asset": record.asset,
        "network": record.network,
        "fromAddress": record.from_address,
        "toAddress": record.to_address,
        "createdAt": record.created_at.to_string(),
    })
}

/// The JSON view of one ledger event for API responses.
pub fn ledger_json(record: &WhopLedgerRecord) -> serde_json::Value {
    json!({
        "id": record.id,
        "projectId": record.project_id,
        "sessionId": record.session_id,
        "kind": record.kind,
        "providerObjectId": record.provider_object_id,
        "amountMinor": record.amount_minor,
        "currency": record.currency,
        "disputeStatus": record.dispute_status,
        "origin": record.origin,
        "detail": record.detail,
        "createdAt": record.created_at.to_string(),
    })
}
