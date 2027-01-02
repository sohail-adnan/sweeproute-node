//! Sweep settings and open-sweep age (split from `db/sweeps.rs` into `db/sweeps/settings.rs` for
//! the line-cap ratchet; behaviour unchanged by the move).

use sqlx::Row;
use uuid::Uuid;

use super::super::records::{fetch_all_mapped, fetch_one_get, fetch_one_mapped, row_get};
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
        fetch_one_mapped(
            &self.pool,
            sqlx::query(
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
            .bind(contract_rate_bps),
            |row| {
                row_get!(row => SweepSettingRecord {
                    id,
                    project_id,
                    chain_id,
                    token_address,
                    token_symbol,
                    token_decimals,
                    address_activation_balance,
                    min_sweep_amount,
                    max_sweep_wait_secs,
                    fee_status,
                    contract_rate_bps,
                    last_swept_at,
                    updated_at,
                })
            },
        )
        .await
    }

    pub async fn list_sweep_settings(
        &self,
        project_id: Uuid,
    ) -> Result<Vec<SweepSettingRecord>, sqlx::Error> {
        fetch_all_mapped(
            &self.pool,
            sqlx::query(
                "SELECT id, project_id, chain_id, token_address, token_symbol, token_decimals,
                    address_activation_balance, min_sweep_amount, max_sweep_wait_secs,
                    fee_status, contract_rate_bps, last_swept_at, updated_at
             FROM sweep_settings WHERE project_id = $1 ORDER BY chain_id, token_symbol",
            )
            .bind(project_id),
            |r| {
                row_get!(r => SweepSettingRecord {
                    id,
                    project_id,
                    chain_id,
                    token_address,
                    token_symbol,
                    token_decimals,
                    address_activation_balance,
                    min_sweep_amount,
                    max_sweep_wait_secs,
                    fee_status,
                    contract_rate_bps,
                    last_swept_at,
                    updated_at,
                })
            },
        )
        .await
    }
}

impl NodeDb {
    /// Age in seconds of the oldest open (not terminal) sweep batch,
    /// for the alerts module. None when no sweep is open.
    pub async fn oldest_open_sweep_age_secs(&self) -> Result<Option<i64>, sqlx::Error> {
        fetch_one_get(
            &self.pool,
            sqlx::query(
                "SELECT EXTRACT(EPOCH FROM (now() - MIN(created_at)))::bigint AS age_secs \
             FROM sweep_batches WHERE status IN ('prepared','submitted')",
            ),
            "age_secs",
        )
        .await
    }
}
