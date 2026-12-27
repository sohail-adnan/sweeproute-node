//! Sweep settings and open-sweep age (split from `db/sweeps.rs` into `db/sweeps/settings.rs` for
//! the line-cap ratchet; behaviour unchanged by the move).

use sqlx::Row;
use uuid::Uuid;

use super::super::{NodeDb, SweepSettingRecord};

impl NodeDb {
    #[allow(clippy::too_many_arguments)]
    pub async fn upsert_sweep_setting(
        &self,
        project_id: Uuid,
        chain_id: i64,
        token_address: &str,
        token_symbol: &str,
        token_decimals: i16,
        activation_balance: &str,
        min_sweep_amount: &str,
        max_sweep_wait_secs: i32,
        fee_status: &str,
        contract_rate_bps: i16,
    ) -> Result<SweepSettingRecord, sqlx::Error> {
        let row = sqlx::query(
            "INSERT INTO sweep_settings (
                id, project_id, chain_id, token_address, token_symbol, token_decimals,
                address_activation_balance, min_sweep_amount, max_sweep_wait_secs,
                fee_status, contract_rate_bps, updated_at
             ) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,now())
             ON CONFLICT (project_id, chain_id, token_address) DO UPDATE SET
                token_symbol = EXCLUDED.token_symbol,
                token_decimals = EXCLUDED.token_decimals,
                address_activation_balance = EXCLUDED.address_activation_balance,
                min_sweep_amount = EXCLUDED.min_sweep_amount,
                max_sweep_wait_secs = EXCLUDED.max_sweep_wait_secs,
                fee_status = EXCLUDED.fee_status,
                contract_rate_bps = EXCLUDED.contract_rate_bps,
                updated_at = now()
             RETURNING id, project_id, chain_id, token_address, token_symbol, token_decimals,
                       address_activation_balance, min_sweep_amount, max_sweep_wait_secs,
                       fee_status, contract_rate_bps, last_swept_at, updated_at",
        )
        .bind(Uuid::new_v4())
        .bind(project_id)
        .bind(chain_id)
        .bind(token_address)
        .bind(token_symbol)
        .bind(token_decimals)
        .bind(activation_balance)
        .bind(min_sweep_amount)
        .bind(max_sweep_wait_secs)
        .bind(fee_status)
        .bind(contract_rate_bps)
        .fetch_one(&self.pool)
        .await?;

        Ok(SweepSettingRecord {
            id: row.get("id"),
            project_id: row.get("project_id"),
            chain_id: row.get("chain_id"),
            token_address: row.get("token_address"),
            token_symbol: row.get("token_symbol"),
            token_decimals: row.get("token_decimals"),
            address_activation_balance: row.get("address_activation_balance"),
            min_sweep_amount: row.get("min_sweep_amount"),
            max_sweep_wait_secs: row.get("max_sweep_wait_secs"),
            fee_status: row.get("fee_status"),
            contract_rate_bps: row.get("contract_rate_bps"),
            last_swept_at: row.get("last_swept_at"),
            updated_at: row.get("updated_at"),
        })
    }

    pub async fn list_sweep_settings(
        &self,
        project_id: Uuid,
    ) -> Result<Vec<SweepSettingRecord>, sqlx::Error> {
        let rows = sqlx::query(
            "SELECT id, project_id, chain_id, token_address, token_symbol, token_decimals,
                    address_activation_balance, min_sweep_amount, max_sweep_wait_secs,
                    fee_status, contract_rate_bps, last_swept_at, updated_at
             FROM sweep_settings WHERE project_id = $1 ORDER BY chain_id, token_symbol",
        )
        .bind(project_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|r| SweepSettingRecord {
                id: r.get("id"),
                project_id: r.get("project_id"),
                chain_id: r.get("chain_id"),
                token_address: r.get("token_address"),
                token_symbol: r.get("token_symbol"),
                token_decimals: r.get("token_decimals"),
                address_activation_balance: r.get("address_activation_balance"),
                min_sweep_amount: r.get("min_sweep_amount"),
                max_sweep_wait_secs: r.get("max_sweep_wait_secs"),
                fee_status: r.get("fee_status"),
                contract_rate_bps: r.get("contract_rate_bps"),
                last_swept_at: r.get("last_swept_at"),
                updated_at: r.get("updated_at"),
            })
            .collect())
    }
}

impl NodeDb {
    /// Age in seconds of the oldest open (not terminal) sweep batch,
    /// for the alerts module. None when no sweep is open.
    pub async fn oldest_open_sweep_age_secs(&self) -> Result<Option<i64>, sqlx::Error> {
        let row = sqlx::query(
            "SELECT EXTRACT(EPOCH FROM (now() - MIN(created_at)))::bigint AS age_secs \
             FROM sweep_batches WHERE status IN ('prepared','submitted')",
        )
        .fetch_one(&self.pool)
        .await?;
        Ok(row.get::<Option<i64>, _>("age_secs"))
    }
}
