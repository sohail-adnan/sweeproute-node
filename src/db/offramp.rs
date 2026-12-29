//! Merchant off-ramp persistence (feature `offramp`,
//! migration 0025): connection records and conversion jobs.
//!
//! The API key value never lives in these tables — only its
//! `secret://` reference. Job stage history is the shared
//! `audit_logs` table; this file writes those rows through
//! the [`OfframpStore`] implementation below.

use std::str::FromStr;

use rust_decimal::Decimal;
use sqlx::PgPool;

use super::{NodeDb, OffsetDateTime, Row, Uuid};
use crate::exchange_conversion::SellRule;
use crate::offramp::{JobStage, OfframpError, OfframpJob, OfframpStore};

/// One merchant's off-ramp connection: his own exchange
/// account, his registered bank account, his sell rule, and
/// the maker-checker change control over bank and key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OfframpConnectionRecord {
    /// Connection id.
    pub id: Uuid,
    /// Owning tenant.
    pub tenant_id: Uuid,
    /// Merchant project that owns the connection.
    pub project_id: Uuid,
    /// Adapter profile name.
    pub exchange_profile: String,
    /// Venue API base URL (sandbox rules from PR 297 apply).
    pub base_url: String,
    /// `secret://` reference to the API key, never a value.
    pub api_key_ref: String,
    /// Wallet-registry entry id of the registered bank account.
    pub bank_wallet_entry_id: String,
    /// Venue-side id of that same bank account.
    pub exchange_bank_id: String,
    /// Fiat currency sold into.
    pub fiat_currency: String,
    /// `market` or `limit`.
    pub sell_rule: String,
    /// Limit floor rate (decimal string), for the limit rule.
    pub limit_floor_rate: Option<String>,
    /// Optional per-connection daily cap, token minor units.
    pub daily_cap_minor: Option<i64>,
    /// `active` or `paused`.
    pub status: String,
    /// Pending bank entry id (maker-checker change control).
    pub pending_bank_wallet_entry_id: Option<String>,
    /// Pending venue bank id.
    pub pending_exchange_bank_id: Option<String>,
    /// Pending key reference.
    pub pending_api_key_ref: Option<String>,
    /// Who proposed the pending change.
    pub pending_proposed_by: Option<String>,
    /// When the pending change was proposed.
    pub pending_proposed_at: Option<OffsetDateTime>,
    /// When the pending change becomes usable (cooling).
    pub pending_effective_at: Option<OffsetDateTime>,
    /// Creation time.
    pub created_at: OffsetDateTime,
    /// Last update time.
    pub updated_at: OffsetDateTime,
}

impl OfframpConnectionRecord {
    /// The typed sell rule for the job snapshot.
    #[must_use]
    pub fn sell_rule_typed(&self) -> SellRule {
        match (self.sell_rule.as_str(), &self.limit_floor_rate) {
            ("limit", Some(rate)) => Decimal::from_str(rate)
                .map_or(SellRule::Market, |floor_rate| SellRule::Limit {
                    floor_rate,
                }),
            _ => SellRule::Market,
        }
    }
}

const CONNECTION_COLUMNS: &str = "id, tenant_id, project_id, exchange_profile, base_url, \
    api_key_ref, bank_wallet_entry_id, exchange_bank_id, fiat_currency, sell_rule, \
    limit_floor_rate, daily_cap_minor, status, pending_bank_wallet_entry_id, \
    pending_exchange_bank_id, pending_api_key_ref, pending_proposed_by, \
    pending_proposed_at, pending_effective_at, created_at, updated_at";

fn connection_from_row(
    row: &sqlx::postgres::PgRow,
) -> Result<OfframpConnectionRecord, sqlx::Error> {
    Ok(OfframpConnectionRecord {
        id: row.try_get("id")?,
        tenant_id: row.try_get("tenant_id")?,
        project_id: row.try_get("project_id")?,
        exchange_profile: row.try_get("exchange_profile")?,
        base_url: row.try_get("base_url")?,
        api_key_ref: row.try_get("api_key_ref")?,
        bank_wallet_entry_id: row.try_get("bank_wallet_entry_id")?,
        exchange_bank_id: row.try_get("exchange_bank_id")?,
        fiat_currency: row.try_get("fiat_currency")?,
        sell_rule: row.try_get("sell_rule")?,
        limit_floor_rate: row.try_get("limit_floor_rate")?,
        daily_cap_minor: row.try_get("daily_cap_minor")?,
        status: row.try_get("status")?,
        pending_bank_wallet_entry_id: row.try_get("pending_bank_wallet_entry_id")?,
        pending_exchange_bank_id: row.try_get("pending_exchange_bank_id")?,
        pending_api_key_ref: row.try_get("pending_api_key_ref")?,
        pending_proposed_by: row.try_get("pending_proposed_by")?,
        pending_proposed_at: row.try_get("pending_proposed_at")?,
        pending_effective_at: row.try_get("pending_effective_at")?,
        created_at: row.try_get("created_at")?,
        updated_at: row.try_get("updated_at")?,
    })
}

const JOB_COLUMNS: &str = "id, tenant_id, project_id, connection_id, wallet_entry_id, \
    wallet_address, chain_id, asset, network, decimals, amount_minor, fiat_currency, \
    sell_rule, limit_floor_rate, exchange_bank_id, deposit_address, deposit_memo, \
    estimate_rate, estimate_fiat_minor, estimate_fee_minor, transfer_tx_hash, \
    exchange_deposit_id, credited_amount_minor, sell_order_id, gross_fiat_minor, \
    trading_fee_fiat_minor, net_fiat_minor, withdrawal_id, withdrawal_fee_fiat_minor, \
    final_fiat_minor, stage, failed_stage, failure_reason, created_at, updated_at";

fn decimal_text(value: Option<Decimal>) -> Option<String> {
    value.map(|v| v.to_string())
}

fn job_from_row(row: &sqlx::postgres::PgRow) -> Result<OfframpJob, sqlx::Error> {
    let sell_rule_raw: String = row.try_get("sell_rule")?;
    let floor_raw: Option<String> = row.try_get("limit_floor_rate")?;
    let sell_rule = match (sell_rule_raw.as_str(), &floor_raw) {
        ("limit", Some(rate)) => Decimal::from_str(rate).map_or(SellRule::Market, |floor_rate| {
            SellRule::Limit { floor_rate }
        }),
        _ => SellRule::Market,
    };
    let stage_raw: String = row.try_get("stage")?;
    let failed_raw: Option<String> = row.try_get("failed_stage")?;
    let created: OffsetDateTime = row.try_get("created_at")?;
    let updated: OffsetDateTime = row.try_get("updated_at")?;
    let estimate_raw: Option<String> = row.try_get("estimate_rate")?;
    Ok(OfframpJob {
        id: row.try_get("id")?,
        tenant_id: row.try_get("tenant_id")?,
        project_id: row.try_get("project_id")?,
        connection_id: row.try_get("connection_id")?,
        wallet_entry_id: row.try_get("wallet_entry_id")?,
        wallet_address: row.try_get("wallet_address")?,
        chain_id: row.try_get::<i64, _>("chain_id")? as u64,
        asset: row.try_get("asset")?,
        network: row.try_get("network")?,
        decimals: row.try_get::<i32, _>("decimals")? as u32,
        amount_minor: row.try_get("amount_minor")?,
        fiat_currency: row.try_get("fiat_currency")?,
        sell_rule,
        exchange_bank_id: row.try_get("exchange_bank_id")?,
        deposit_address: row.try_get("deposit_address")?,
        deposit_memo: row.try_get("deposit_memo")?,
        estimate_rate: estimate_raw.and_then(|text| Decimal::from_str(&text).ok()),
        estimate_fiat_minor: row.try_get("estimate_fiat_minor")?,
        estimate_fee_minor: row.try_get("estimate_fee_minor")?,
        transfer_tx_hash: row.try_get("transfer_tx_hash")?,
        exchange_deposit_id: row.try_get("exchange_deposit_id")?,
        credited_amount_minor: row.try_get("credited_amount_minor")?,
        sell_order_id: row.try_get("sell_order_id")?,
        gross_fiat_minor: row.try_get("gross_fiat_minor")?,
        trading_fee_fiat_minor: row.try_get("trading_fee_fiat_minor")?,
        net_fiat_minor: row.try_get("net_fiat_minor")?,
        withdrawal_id: row.try_get("withdrawal_id")?,
        withdrawal_fee_fiat_minor: row.try_get("withdrawal_fee_fiat_minor")?,
        final_fiat_minor: row.try_get("final_fiat_minor")?,
        stage: JobStage::from_wire(&stage_raw).ok_or_else(|| {
            sqlx::Error::Decode(format!("unknown offramp job stage: {stage_raw}").into())
        })?,
        failed_stage: failed_raw.and_then(|raw| JobStage::from_wire(&raw)),
        failure_reason: row.try_get("failure_reason")?,
        created_at: created.unix_timestamp(),
        updated_at: updated.unix_timestamp(),
    })
}

impl NodeDb {
    /// Insert or replace the project's connection record.
    ///
    /// # Errors
    /// Returns [`sqlx::Error`] on database failure.
    pub async fn upsert_offramp_connection(
        &self,
        record: &OfframpConnectionRecord,
    ) -> Result<(), sqlx::Error> {
        sqlx::query(
            "INSERT INTO offramp_connections (id, tenant_id, project_id, exchange_profile, \
             base_url, api_key_ref, bank_wallet_entry_id, exchange_bank_id, fiat_currency, \
             sell_rule, limit_floor_rate, daily_cap_minor, status, \
             pending_bank_wallet_entry_id, pending_exchange_bank_id, pending_api_key_ref, \
             pending_proposed_by, pending_proposed_at, pending_effective_at) \
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19) \
             ON CONFLICT (project_id) DO UPDATE SET \
             exchange_profile = EXCLUDED.exchange_profile, base_url = EXCLUDED.base_url, \
             api_key_ref = EXCLUDED.api_key_ref, \
             bank_wallet_entry_id = EXCLUDED.bank_wallet_entry_id, \
             exchange_bank_id = EXCLUDED.exchange_bank_id, \
             fiat_currency = EXCLUDED.fiat_currency, sell_rule = EXCLUDED.sell_rule, \
             limit_floor_rate = EXCLUDED.limit_floor_rate, \
             daily_cap_minor = EXCLUDED.daily_cap_minor, status = EXCLUDED.status, \
             pending_bank_wallet_entry_id = EXCLUDED.pending_bank_wallet_entry_id, \
             pending_exchange_bank_id = EXCLUDED.pending_exchange_bank_id, \
             pending_api_key_ref = EXCLUDED.pending_api_key_ref, \
             pending_proposed_by = EXCLUDED.pending_proposed_by, \
             pending_proposed_at = EXCLUDED.pending_proposed_at, \
             pending_effective_at = EXCLUDED.pending_effective_at, \
             updated_at = now()",
        )
        .bind(record.id)
        .bind(record.tenant_id)
        .bind(record.project_id)
        .bind(&record.exchange_profile)
        .bind(&record.base_url)
        .bind(&record.api_key_ref)
        .bind(&record.bank_wallet_entry_id)
        .bind(&record.exchange_bank_id)
        .bind(&record.fiat_currency)
        .bind(&record.sell_rule)
        .bind(&record.limit_floor_rate)
        .bind(record.daily_cap_minor)
        .bind(&record.status)
        .bind(&record.pending_bank_wallet_entry_id)
        .bind(&record.pending_exchange_bank_id)
        .bind(&record.pending_api_key_ref)
        .bind(&record.pending_proposed_by)
        .bind(record.pending_proposed_at)
        .bind(record.pending_effective_at)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// The project's connection, when one exists.
    ///
    /// # Errors
    /// Returns [`sqlx::Error`] on database failure.
    pub async fn offramp_connection_by_project(
        &self,
        project_id: Uuid,
    ) -> Result<Option<OfframpConnectionRecord>, sqlx::Error> {
        let row = sqlx::query(&format!(
            "SELECT {CONNECTION_COLUMNS} FROM offramp_connections WHERE project_id = $1"
        ))
        .bind(project_id)
        .fetch_optional(&self.pool)
        .await?;
        row.as_ref().map(connection_from_row).transpose()
    }

    /// One connection by id.
    ///
    /// # Errors
    /// Returns [`sqlx::Error`] on database failure.
    pub async fn offramp_connection_by_id(
        &self,
        id: Uuid,
    ) -> Result<Option<OfframpConnectionRecord>, sqlx::Error> {
        let row = sqlx::query(&format!(
            "SELECT {CONNECTION_COLUMNS} FROM offramp_connections WHERE id = $1"
        ))
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;
        row.as_ref().map(connection_from_row).transpose()
    }

    /// Jobs for one project, newest first.
    ///
    /// # Errors
    /// Returns [`sqlx::Error`] on database failure.
    pub async fn list_offramp_jobs(
        &self,
        project_id: Uuid,
        limit: i64,
    ) -> Result<Vec<OfframpJob>, sqlx::Error> {
        let rows = sqlx::query(&format!(
            "SELECT {JOB_COLUMNS} FROM offramp_jobs \
             WHERE project_id = $1 ORDER BY created_at DESC LIMIT $2"
        ))
        .bind(project_id)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(job_from_row).collect()
    }

    /// Jobs across one tenant, newest first (operator
    /// read-only oversight).
    ///
    /// # Errors
    /// Returns [`sqlx::Error`] on database failure.
    pub async fn list_offramp_jobs_for_tenant(
        &self,
        tenant_id: Uuid,
        limit: i64,
    ) -> Result<Vec<OfframpJob>, sqlx::Error> {
        let rows = sqlx::query(&format!(
            "SELECT {JOB_COLUMNS} FROM offramp_jobs \
             WHERE tenant_id = $1 ORDER BY created_at DESC LIMIT $2"
        ))
        .bind(tenant_id)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(job_from_row).collect()
    }

    /// Token minor units committed today (UTC) by one
    /// project: jobs created since `day_start` that left
    /// `awaiting_transfer` (a transfer was submitted, so the
    /// amount is committed). The daily-cap input.
    ///
    /// # Errors
    /// Returns [`sqlx::Error`] on database failure.
    pub async fn offramp_daily_committed_minor(
        &self,
        project_id: Uuid,
        day_start: OffsetDateTime,
    ) -> Result<i64, sqlx::Error> {
        let row = sqlx::query(
            "SELECT COALESCE(SUM(amount_minor), 0)::bigint AS total FROM offramp_jobs \
             WHERE project_id = $1 AND created_at >= $2 \
             AND stage <> 'awaiting_transfer'",
        )
        .bind(project_id)
        .bind(day_start)
        .fetch_one(&self.pool)
        .await?;
        row.try_get("total")
    }

    /// The Postgres-backed job store for the driver.
    #[must_use]
    pub fn offramp_store(&self) -> PgOfframpStore {
        PgOfframpStore {
            pool: self.pool.clone(),
        }
    }
}

/// [`OfframpStore`] over the shared Postgres pool.
#[derive(Clone)]
pub struct PgOfframpStore {
    pool: PgPool,
}

fn store_error(error: sqlx::Error) -> OfframpError {
    OfframpError::Store(error.to_string())
}

impl OfframpStore for PgOfframpStore {
    async fn create_job(&self, job: &OfframpJob) -> Result<(), OfframpError> {
        let (rule, floor) = match job.sell_rule {
            SellRule::Market => ("market", None),
            SellRule::Limit { floor_rate } => ("limit", Some(floor_rate.to_string())),
        };
        sqlx::query(
            "INSERT INTO offramp_jobs (id, tenant_id, project_id, connection_id, \
             wallet_entry_id, wallet_address, chain_id, asset, network, decimals, \
             amount_minor, fiat_currency, sell_rule, limit_floor_rate, exchange_bank_id, \
             deposit_address, deposit_memo, estimate_rate, estimate_fiat_minor, \
             estimate_fee_minor, stage) \
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19,$20,$21)",
        )
        .bind(job.id)
        .bind(job.tenant_id)
        .bind(job.project_id)
        .bind(job.connection_id)
        .bind(&job.wallet_entry_id)
        .bind(&job.wallet_address)
        .bind(job.chain_id as i64)
        .bind(&job.asset)
        .bind(&job.network)
        .bind(job.decimals as i32)
        .bind(job.amount_minor)
        .bind(&job.fiat_currency)
        .bind(rule)
        .bind(floor)
        .bind(&job.exchange_bank_id)
        .bind(&job.deposit_address)
        .bind(&job.deposit_memo)
        .bind(decimal_text(job.estimate_rate))
        .bind(job.estimate_fiat_minor)
        .bind(job.estimate_fee_minor)
        .bind(job.stage.as_str())
        .execute(&self.pool)
        .await
        .map_err(store_error)?;
        Ok(())
    }

    async fn job(&self, id: Uuid) -> Result<Option<OfframpJob>, OfframpError> {
        let row = sqlx::query(&format!(
            "SELECT {JOB_COLUMNS} FROM offramp_jobs WHERE id = $1"
        ))
        .bind(id)
        .fetch_optional(&self.pool)
        .await
        .map_err(store_error)?;
        row.as_ref()
            .map(job_from_row)
            .transpose()
            .map_err(store_error)
    }

    async fn save_job(&self, job: &OfframpJob) -> Result<(), OfframpError> {
        let updated = OffsetDateTime::from_unix_timestamp(job.updated_at)
            .unwrap_or(OffsetDateTime::UNIX_EPOCH);
        sqlx::query(
            "UPDATE offramp_jobs SET transfer_tx_hash = $2, exchange_deposit_id = $3, \
             credited_amount_minor = $4, sell_order_id = $5, gross_fiat_minor = $6, \
             trading_fee_fiat_minor = $7, net_fiat_minor = $8, withdrawal_id = $9, \
             withdrawal_fee_fiat_minor = $10, final_fiat_minor = $11, stage = $12, \
             failed_stage = $13, failure_reason = $14, updated_at = $15 WHERE id = $1",
        )
        .bind(job.id)
        .bind(&job.transfer_tx_hash)
        .bind(&job.exchange_deposit_id)
        .bind(job.credited_amount_minor)
        .bind(&job.sell_order_id)
        .bind(job.gross_fiat_minor)
        .bind(job.trading_fee_fiat_minor)
        .bind(job.net_fiat_minor)
        .bind(&job.withdrawal_id)
        .bind(job.withdrawal_fee_fiat_minor)
        .bind(job.final_fiat_minor)
        .bind(job.stage.as_str())
        .bind(job.failed_stage.map(|stage| stage.as_str()))
        .bind(&job.failure_reason)
        .bind(updated)
        .execute(&self.pool)
        .await
        .map_err(store_error)?;
        Ok(())
    }

    async fn audit(
        &self,
        tenant_id: Uuid,
        action: &str,
        details: serde_json::Value,
    ) -> Result<(), OfframpError> {
        sqlx::query("INSERT INTO audit_logs (tenant_id, action, details) VALUES ($1,$2,$3)")
            .bind(tenant_id)
            .bind(action)
            .bind(details)
            .execute(&self.pool)
            .await
            .map_err(store_error)?;
        Ok(())
    }
}
