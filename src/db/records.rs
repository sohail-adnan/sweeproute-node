//! Row/record types and webhook SQL constants (split from `db.rs`
//! for SR-QUAL-04; behaviour unchanged, stored names frozen).

use serde::{Deserialize, Serialize};
use sqlx::Row;
use time::OffsetDateTime;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TenantRecord {
    pub id: Uuid,
    pub name: String,
    pub mode: String,
    pub operator_collector: String,
}

#[derive(Debug, Clone)]
pub struct UserRow {
    pub id: Uuid,
    pub tenant_id: Uuid,
    pub email: String,
    pub password_hash: String,
    pub role: String,
    pub totp_secret_ref: Option<String>,
    pub totp_secret_fingerprint: Option<String>,
    pub totp_pending_secret_ref: Option<String>,
    pub totp_pending_secret_fingerprint: Option<String>,
    pub totp_pending_expires_at: Option<OffsetDateTime>,
    pub totp_enabled: bool,
    pub last_totp_step: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectRecord {
    pub id: Uuid,
    pub tenant_id: Uuid,
    pub name: String,
    pub recipient_address: String,
    pub fee_payer_mode: String,
    pub webhook_url: Option<String>,
    pub operator_fee_bps: i16,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    /// Set when the merchant was removed (disabled). Removal never
    /// deletes rows: old paid deposits still sweep.
    #[serde(with = "time::serde::rfc3339::option")]
    pub disabled_at: Option<OffsetDateTime>,
}

/// Safe user list row: never carries a password hash or secret reference.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UserSummary {
    pub id: Uuid,
    pub email: String,
    pub role: String,
    pub totp_enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SweepSettingRecord {
    pub id: Uuid,
    pub project_id: Uuid,
    pub chain_id: i64,
    pub token_address: String,
    pub token_symbol: String,
    pub token_decimals: i16,
    pub address_activation_balance: String,
    pub min_sweep_amount: String,
    pub max_sweep_wait_secs: i32,
    pub fee_status: String,
    pub contract_rate_bps: i16,
    #[serde(with = "time::serde::rfc3339::option")]
    pub last_swept_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339")]
    pub updated_at: OffsetDateTime,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PaymentRecord {
    pub id: Uuid,
    pub project_id: Uuid,
    pub chain_id: i64,
    pub token_address: String,
    pub token_symbol: String,
    pub token_decimals: i16,
    pub deposit_address: String,
    pub order_id: String,
    pub base_amount: String,
    pub expected_amount: String,
    pub received_amount: String,
    pub platform_fee: String,
    pub operator_fee: String,
    pub net_amount: String,
    pub fee_payer_mode: String,
    pub status: String,
    pub confirmations: i32,
    #[serde(with = "time::serde::rfc3339")]
    pub expires_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

#[derive(Debug, Clone)]
pub struct WatchedAddress {
    pub deposit_address: String,
}

/// One confirmed batch item with the fee terms it was swept
/// under, read back for the platform-fee accrual the fee
/// auto-sweep wiring records when a batch confirms (C46).
/// Terms come from the deposit row the batch was built from,
/// so the recomputed split is the split the factory executed.
#[derive(Debug, Clone)]
pub struct SweepBatchFeeItem {
    pub payment_id: Uuid,
    pub project_id: Uuid,
    pub chain_id: i64,
    pub gross_amount: String,
    pub expected_decimals: i16,
    pub flat_fee_usd_micros: i32,
    pub platform_fee_bps: i16,
    pub operator_fee_bps: i16,
    pub operator_collector: String,
}

#[derive(Debug, Clone)]
pub struct SweepCandidate {
    pub payment_id: Uuid,
    pub deposit_address_id: Uuid,
    pub chain_id: i64,
    pub token_address: String,
    pub expected_decimals: i16,
    pub flat_fee_usd_micros: i32,
    pub platform_fee_bps: i16,
    pub operator_fee_bps: i16,
    pub min_gross_amount: String,
    pub recipient_address: String,
    pub operator_collector: String,
    pub order_id_bytes32: String,
    pub received_amount: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SweepBatchRecord {
    pub id: Uuid,
    pub tenant_id: Option<Uuid>,
    pub chain_id: i64,
    pub status: String,
    pub factory_address: Option<String>,
    pub calldata: Option<String>,
    pub total_gross: String,
    pub trigger_mode: String,
    pub tx_hash: Option<String>,
    pub item_count: i32,
    #[serde(with = "time::serde::rfc3339::option")]
    pub confirmed_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

/// One batch item's deposit, for on-chain reconciliation proof (C8.E4).
#[derive(Debug, Clone)]
pub struct SweepDepositRow {
    pub deposit_address: String,
    pub token_address: String,
    pub gross_amount: String,
}

#[derive(Debug, Clone)]
pub struct WebhookJob {
    pub id: Uuid,
    pub event_type: String,
    pub payload: serde_json::Value,
    pub attempts: i32,
    /// Lease token stamped at claim time; only this holder may record a result.
    pub lease_token: Uuid,
    pub webhook_url: Option<String>,
    pub webhook_secret_ref: Option<String>,
    pub webhook_secret_fingerprint: Option<String>,
}

/// Claim due deliveries under a fresh lease. Rows under an unexpired lease,
/// not yet due, delivered, or dead-lettered are never claimed, so one stuck
/// or permanently failing delivery cannot block the others.
pub const CLAIM_DUE_WEBHOOKS_SQL: &str = "WITH due AS ( \
    SELECT w.id FROM webhook_deliveries w \
    WHERE w.status = 'pending' AND w.next_retry_at <= now() \
      AND (w.lease_expires_at IS NULL OR w.lease_expires_at <= now()) \
    ORDER BY w.created_at ASC LIMIT $1 FOR UPDATE OF w SKIP LOCKED) \
    UPDATE webhook_deliveries w \
    SET lease_token = gen_random_uuid(), \
        lease_expires_at = now() + interval '180 seconds', updated_at = now() \
    FROM due, projects p \
    WHERE w.id = due.id AND p.id = w.project_id \
    RETURNING w.id, w.event_type, w.payload, w.attempts, w.lease_token, \
              p.webhook_url, p.webhook_secret_ref, p.webhook_secret_fingerprint";

/// Record one attempt outcome. Guarded by the lease token and `pending`
/// status, and increments `attempts` atomically, so a stale worker whose
/// lease expired (and was reclaimed) affects zero rows.
pub const MARK_WEBHOOK_RESULT_SQL: &str = "UPDATE webhook_deliveries SET \
    attempts = attempts + 1, status = $3, last_http_status = $4, last_error = $5, \
    delivered_at = CASE WHEN $3 = 'delivered' THEN now() ELSE delivered_at END, \
    dead_lettered_at = CASE WHEN $3 = 'failed' THEN now() ELSE NULL END, \
    next_retry_at = CASE WHEN $3 = 'pending' \
        THEN now() + ($6 || ' seconds')::interval ELSE next_retry_at END, \
    lease_token = NULL, lease_expires_at = NULL, updated_at = now() \
    WHERE id = $1 AND lease_token = $2 AND status = 'pending'";

/// Manual retry: only a dead-lettered delivery may be requeued, with its
/// attempts and lease reset. Delivered/pending rows are never resurrected.
pub const RETRY_WEBHOOK_SQL: &str = "UPDATE webhook_deliveries w \
    SET status = 'pending', attempts = 0, next_retry_at = now(), \
        lease_token = NULL, lease_expires_at = NULL, dead_lettered_at = NULL, \
        last_error = NULL, updated_at = now() \
    FROM projects p \
    WHERE w.id = $1 AND w.project_id = p.id AND p.tenant_id = $2 \
      AND w.status = 'failed'";

pub const UPDATE_PROJECT_WEBHOOK_SQL: &str = "WITH target AS ( \
    SELECT id, webhook_secret_ref AS previous_webhook_secret_ref FROM projects \
    WHERE id = $1 AND tenant_id = $2 FOR UPDATE), \
    updated AS ( \
    UPDATE projects p SET \
        webhook_url = CASE WHEN $3 THEN $4 ELSE p.webhook_url END, \
        webhook_secret_ref = COALESCE($5, p.webhook_secret_ref), \
        webhook_secret_fingerprint = COALESCE($6, p.webhook_secret_fingerprint) \
    FROM target t WHERE p.id = t.id \
    RETURNING p.id, p.tenant_id, p.name, p.recipient_address, p.fee_payer_mode, \
              p.webhook_url, p.operator_fee_bps, p.created_at, p.disabled_at, \
              CASE WHEN $5 IS NOT NULL THEN t.previous_webhook_secret_ref END \
                  AS replaced_webhook_secret_ref) \
    SELECT * FROM updated";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RetryWebhookOutcome {
    Requeued,
    NotFound,
    NotRetryable,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WebhookDeliveryRecord {
    pub id: Uuid,
    pub project_id: Uuid,
    pub event_type: String,
    pub attempts: i32,
    pub status: String,
    pub last_http_status: Option<i32>,
    pub last_error: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub next_retry_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    pub delivered_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub dead_lettered_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub lease_expires_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

#[derive(Debug, Clone)]
pub struct RefreshSession {
    pub family_id: Uuid,
    pub tenant_id: Uuid,
    pub user_id: Uuid,
    pub email: String,
    pub role: String,
    pub totp_enabled: bool,
}

#[derive(Debug, Clone)]
pub enum RefreshRotate {
    Rotated(RefreshSession),
    /// Unknown, expired, or already-revoked token. Nothing was revoked.
    Invalid,
    /// Already-rotated token presented again; the family is now revoked.
    Replay,
}

/// A claimed password-reset token (story U1): the account a valid,
/// unused, unexpired reset token belongs to. The token itself is
/// never returned — the DB layer only ever sees its SHA-256 hash.
#[derive(Debug, Clone)]
pub struct PasswordResetClaim {
    pub tenant_id: Uuid,
    pub user_id: Uuid,
    pub email: String,
}

// ---------------------------------------------------------------------------
// Shared database-access shapes for the whole db layer (cleanup
// packet N-D3): the row-mapping literal and the query tails every
// db module used to spell out per query. Each helper runs exactly
// the operations its call sites used to write — same SQL text,
// same bind order, same executor, same `?` error path — so
// behaviour is unchanged; only the spelling is shared once.

/// Build a record from a row by reading every named field from
/// the column of the same name: `row_get!(row => Record { id })`
/// expands to `Record { id: row.get("id") }`.
macro_rules! row_get {
    ($row:expr => $record:ident { $($field:ident),+ $(,)? }) => {
        $record { $($field: $row.get(stringify!($field))),+ }
    };
}
pub(crate) use row_get;

/// A fully bound query, ready to run: the helpers below take
/// the caller's `sqlx::query(...).bind(...)` chain as one value,
/// so the SQL text and bind order stay at the call site exactly
/// as written.
pub(crate) type BoundQuery<'q> =
    sqlx::query::Query<'q, sqlx::Postgres, sqlx::postgres::PgArguments>;

/// Run a bound query, fetch all rows and map each one: the
/// shared form of the `fetch_all` + `iter().map(mapper).collect()`
/// tail the list queries used to spell out.
pub(crate) async fn fetch_all_mapped<'q, T>(
    executor: impl sqlx::Executor<'q, Database = sqlx::Postgres>,
    query: BoundQuery<'q>,
    mapper: fn(&sqlx::postgres::PgRow) -> T,
) -> Result<Vec<T>, sqlx::Error> {
    let rows = query.fetch_all(executor).await?;
    Ok(rows.iter().map(mapper).collect())
}

/// Run a bound query, fetch at most one row and map it when
/// present: the shared form of the `fetch_optional` +
/// `row.as_ref().map(mapper)` tail.
pub(crate) async fn fetch_optional_mapped<'q, T>(
    executor: impl sqlx::Executor<'q, Database = sqlx::Postgres>,
    query: BoundQuery<'q>,
    mapper: impl Fn(&sqlx::postgres::PgRow) -> T,
) -> Result<Option<T>, sqlx::Error> {
    let row = query.fetch_optional(executor).await?;
    Ok(row.as_ref().map(mapper))
}

/// Run a bound query, fetch exactly one row and map it: the
/// shared form of the `fetch_one` + `mapper(&row)` tail.
pub(crate) async fn fetch_one_mapped<'q, E, M, T>(
    executor: E,
    query: BoundQuery<'q>,
    mapper: M,
) -> Result<T, sqlx::Error>
where
    E: sqlx::Executor<'q, Database = sqlx::Postgres>,
    M: Fn(&sqlx::postgres::PgRow) -> T,
{
    let row = query.fetch_one(executor).await?;
    Ok(mapper(&row))
}

/// Run a bound query, fetch exactly one row and read one column
/// from it: the shared form of the `fetch_one` + `row.get(column)`
/// tail the count queries used to spell out.
pub(crate) async fn fetch_one_get<'q, E, T>(
    executor: E,
    query: BoundQuery<'q>,
    column: &'q str,
) -> Result<T, sqlx::Error>
where
    E: sqlx::Executor<'q, Database = sqlx::Postgres>,
    T: for<'r> sqlx::Decode<'r, sqlx::Postgres> + sqlx::Type<sqlx::Postgres>,
{
    let row = query.fetch_one(executor).await?;
    Ok(row.get(column))
}

/// Run a bound statement and discard its result: the shared
/// form of the `execute` + `Ok(())` tail.
pub(crate) async fn execute_ok<'q, E>(
    executor: E,
    query: BoundQuery<'q>,
) -> Result<(), sqlx::Error>
where
    E: sqlx::Executor<'q, Database = sqlx::Postgres>,
{
    query.execute(executor).await?;
    Ok(())
}

/// Run a bound statement and report whether it changed any
/// row: the shared form of the `execute` +
/// `rows_affected() > 0` tail.
pub(crate) async fn execute_affected<'q, E>(
    executor: E,
    query: BoundQuery<'q>,
) -> Result<bool, sqlx::Error>
where
    E: sqlx::Executor<'q, Database = sqlx::Postgres>,
{
    let result = query.execute(executor).await?;
    Ok(result.rows_affected() > 0)
}

/// Run a bound statement and ignore its outcome entirely: the
/// shared form of the fire-and-forget `let _ = ...execute(...).await;`
/// writes (the session-revocation updates).
pub(crate) async fn execute_ignore<'q, E>(executor: E, query: BoundQuery<'q>)
where
    E: sqlx::Executor<'q, Database = sqlx::Postgres>,
{
    let _ = query.execute(executor).await;
}

/// DB-backed tests each get their own database (`<test_db>_<suffix>`):
/// they migrate and truncate, so sharing one scratch database races
/// migration inserts between parallel test threads.
#[cfg(test)]
impl super::NodeDb {
    pub async fn connect_isolated_test_db(url: &str, suffix: &str) -> Self {
        assert!(
            suffix
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_'),
            "test db suffix must be a plain identifier"
        );
        let (base, query) = match url.split_once('?') {
            Some((b, q)) => (b, format!("?{q}")),
            None => (url, String::new()),
        };
        let (prefix, db_name) = base.rsplit_once('/').expect("test db url has a database");
        assert!(db_name.contains("test"), "refusing non-test database");
        let isolated = format!("{db_name}_{suffix}");
        let admin = Self::connect(url, 1).await.expect("connect admin db");
        let exists: bool =
            sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM pg_database WHERE datname = $1)")
                .bind(&isolated)
                .fetch_one(admin.test_pool())
                .await
                .expect("check isolated test db");
        if !exists {
            sqlx::query(&format!("CREATE DATABASE \"{isolated}\""))
                .execute(admin.test_pool())
                .await
                .expect("create isolated test db");
        }
        Self::connect(&format!("{prefix}/{isolated}{query}"), 4)
            .await
            .expect("connect isolated test db")
    }
}
