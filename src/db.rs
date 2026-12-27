//! Hardened PostgreSQL repository for unified Merchant & Operator `sweeproute-node`.

use sqlx::{postgres::PgPoolOptions, PgPool, Row};
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

mod ledger;
mod records;
mod users;
pub use records::*;
mod sweeps;
mod webhook_secrets;
mod webhooks;

#[cfg(test)]
use ledger::{
    canonical_tx_hash, is_reorg_downgrade, CLAIM_DUE_SWEEP_PAYMENTS_SQL, RECORD_DEPOSIT_EVENT_SQL,
    WRITE_AUDIT_TX_SQL,
};
use ledger::{payment_webhook_payload, RECONCILE_CONFIRMATIONS_SQL};

const PROMOTE_TOTP_PENDING_SQL: &str = "UPDATE users SET totp_secret_ref = totp_pending_secret_ref,
                              totp_secret_fingerprint = totp_pending_secret_fingerprint,
                              totp_secret_hex = NULL, totp_enabled = true,
                              totp_pending_secret_ref = NULL,
                              totp_pending_secret_fingerprint = NULL,
                              totp_pending_expires_at = NULL,
                              last_totp_step = $3
             WHERE id = $1 AND totp_pending_secret_ref = $2
               AND totp_pending_expires_at IS NOT NULL
               AND totp_pending_expires_at > now()
               AND last_totp_step < $3";

#[derive(Clone)]
pub struct NodeDb {
    pool: PgPool,
}

impl NodeDb {
    #[cfg(test)]
    pub(crate) fn connect_lazy(database_url: &str) -> Result<Self, sqlx::Error> {
        let pool = PgPoolOptions::new().connect_lazy(database_url)?;
        Ok(Self { pool })
    }

    /// Raw pool for DB-backed clause tests (C9 reorg proof) only.
    #[cfg(test)]
    pub(crate) fn test_pool(&self) -> &PgPool {
        &self.pool
    }

    pub async fn connect(database_url: &str, max_conns: u32) -> Result<Self, sqlx::Error> {
        let pool = PgPoolOptions::new()
            .max_connections(max_conns)
            .connect(database_url)
            .await?;
        Ok(Self { pool })
    }

    pub async fn migrate(&self) -> Result<(), sqlx::migrate::MigrateError> {
        sqlx::migrate!("./migrations").run(&self.pool).await
    }

    pub async fn health(&self) -> bool {
        sqlx::query("SELECT 1").execute(&self.pool).await.is_ok()
    }

    pub async fn create_project(
        &self,
        tenant_id: Uuid,
        name: &str,
        recipient_address: &str,
        fee_payer_mode: &str,
        webhook_url: Option<&str>,
        webhook_secret_ref: &str,
        webhook_secret_fingerprint: &str,
        api_key_hash: &str,
        operator_fee_bps: i16,
    ) -> Result<ProjectRecord, sqlx::Error> {
        let id = Uuid::new_v4();
        let row = sqlx::query(
            "INSERT INTO projects (
                id, tenant_id, name, recipient_address, fee_payer_mode,
                webhook_url, webhook_secret_ref, webhook_secret_fingerprint,
                api_key_hash, operator_fee_bps
             ) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10)
             RETURNING id, tenant_id, name, recipient_address, fee_payer_mode,
                       webhook_url, operator_fee_bps, created_at",
        )
        .bind(id)
        .bind(tenant_id)
        .bind(name)
        .bind(recipient_address)
        .bind(fee_payer_mode)
        .bind(webhook_url)
        .bind(webhook_secret_ref)
        .bind(webhook_secret_fingerprint)
        .bind(api_key_hash)
        .bind(operator_fee_bps)
        .fetch_one(&self.pool)
        .await?;

        Ok(ProjectRecord {
            id: row.get("id"),
            tenant_id: row.get("tenant_id"),
            name: row.get("name"),
            recipient_address: row.get("recipient_address"),
            fee_payer_mode: row.get("fee_payer_mode"),
            webhook_url: row.get("webhook_url"),
            operator_fee_bps: row.get("operator_fee_bps"),
            created_at: row.get("created_at"),
        })
    }

    pub async fn find_project_by_api_key_hash(
        &self,
        key_hash: &str,
    ) -> Result<Option<ProjectRecord>, sqlx::Error> {
        let row = sqlx::query(
            "SELECT id, tenant_id, name, recipient_address, fee_payer_mode,
                    webhook_url, operator_fee_bps, created_at
             FROM projects WHERE api_key_hash = $1",
        )
        .bind(key_hash)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map(|r| ProjectRecord {
            id: r.get("id"),
            tenant_id: r.get("tenant_id"),
            name: r.get("name"),
            recipient_address: r.get("recipient_address"),
            fee_payer_mode: r.get("fee_payer_mode"),
            webhook_url: r.get("webhook_url"),
            operator_fee_bps: r.get("operator_fee_bps"),
            created_at: r.get("created_at"),
        }))
    }

    pub async fn list_projects(&self, tenant_id: Uuid) -> Result<Vec<ProjectRecord>, sqlx::Error> {
        let rows = sqlx::query(
            "SELECT id, tenant_id, name, recipient_address, fee_payer_mode,
                    webhook_url, operator_fee_bps, created_at
             FROM projects WHERE tenant_id = $1 ORDER BY created_at DESC",
        )
        .bind(tenant_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|r| ProjectRecord {
                id: r.get("id"),
                tenant_id: r.get("tenant_id"),
                name: r.get("name"),
                recipient_address: r.get("recipient_address"),
                fee_payer_mode: r.get("fee_payer_mode"),
                webhook_url: r.get("webhook_url"),
                operator_fee_bps: r.get("operator_fee_bps"),
                created_at: r.get("created_at"),
            })
            .collect())
    }

    pub async fn get_project(
        &self,
        tenant_id: Uuid,
        project_id: Uuid,
    ) -> Result<Option<ProjectRecord>, sqlx::Error> {
        let row = sqlx::query(
            "SELECT id, tenant_id, name, recipient_address, fee_payer_mode,
                    webhook_url, operator_fee_bps, created_at
             FROM projects WHERE id = $1 AND tenant_id = $2",
        )
        .bind(project_id)
        .bind(tenant_id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map(|r| ProjectRecord {
            id: r.get("id"),
            tenant_id: r.get("tenant_id"),
            name: r.get("name"),
            recipient_address: r.get("recipient_address"),
            fee_payer_mode: r.get("fee_payer_mode"),
            webhook_url: r.get("webhook_url"),
            operator_fee_bps: r.get("operator_fee_bps"),
            created_at: r.get("created_at"),
        }))
    }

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

    #[allow(clippy::too_many_arguments)]
    pub async fn create_payment_with_deposit(
        &self,
        project_id: Uuid,
        chain_id: i64,
        order_id: &str,
        order_id_bytes32: &str,
        salt: &str,
        recipient_address: &str,
        operator_collector: &str,
        deposit_address: &str,
        token_address: &str,
        token_symbol: &str,
        token_decimals: i16,
        flat_fee_usd_micros: i32,
        platform_fee_bps: i16,
        operator_fee_bps: i16,
        base_amount: &str,
        expected_amount: &str,
        platform_fee: &str,
        operator_fee: &str,
        net_amount: &str,
        fee_payer_mode: &str,
        expires_minutes: i64,
    ) -> Result<PaymentRecord, sqlx::Error> {
        let mut tx = self.pool.begin().await?;
        let tenant_id: Uuid = sqlx::query_scalar("SELECT tenant_id FROM projects WHERE id = $1")
            .bind(project_id)
            .fetch_one(&mut *tx)
            .await?;
        // Reject reused order_id cleanly via unique constraint (never silently overwrite).
        let dep_id = Uuid::new_v4();
        sqlx::query(
            "INSERT INTO deposit_addresses (
                id, project_id, chain_id, order_id, order_id_bytes32, salt,
                recipient_address, operator_collector, deposit_address,
                token_address, expected_decimals, flat_fee_usd_micros,
                platform_fee_bps, operator_fee_bps, min_gross_amount
             ) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15)",
        )
        .bind(dep_id)
        .bind(project_id)
        .bind(chain_id)
        .bind(order_id)
        .bind(order_id_bytes32)
        .bind(salt)
        .bind(recipient_address)
        .bind(operator_collector)
        .bind(deposit_address)
        .bind(token_address)
        .bind(token_decimals)
        .bind(flat_fee_usd_micros)
        .bind(platform_fee_bps)
        .bind(operator_fee_bps)
        .bind(expected_amount)
        .execute(&mut *tx)
        .await?;

        let payment_id = Uuid::new_v4();
        let expires_at =
            OffsetDateTime::now_utc() + Duration::minutes(expires_minutes.clamp(5, 1440));
        let prow = sqlx::query(
            "INSERT INTO payments (
                id, project_id, deposit_address_id, chain_id, token_address, token_symbol, token_decimals,
                base_amount, expected_amount, platform_fee, operator_fee, net_amount, fee_payer_mode, expires_at
             ) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14)
             RETURNING created_at",
        )
        .bind(payment_id)
        .bind(project_id)
        .bind(dep_id)
        .bind(chain_id)
        .bind(token_address)
        .bind(token_symbol)
        .bind(token_decimals)
        .bind(base_amount)
        .bind(expected_amount)
        .bind(platform_fee)
        .bind(operator_fee)
        .bind(net_amount)
        .bind(fee_payer_mode)
        .bind(expires_at)
        .fetch_one(&mut *tx)
        .await?;

        Self::write_audit_tx(
            &mut tx,
            tenant_id,
            "payment.created",
            serde_json::json!({
                "paymentId": payment_id,
                "projectId": project_id,
                "orderId": order_id,
                "chainId": chain_id,
                "depositAddress": deposit_address
            }),
        )
        .await?;

        tx.commit().await?;
        Ok(PaymentRecord {
            id: payment_id,
            project_id,
            chain_id,
            token_address: token_address.to_string(),
            token_symbol: token_symbol.to_string(),
            token_decimals,
            deposit_address: deposit_address.to_string(),
            order_id: order_id.to_string(),
            base_amount: base_amount.to_string(),
            expected_amount: expected_amount.to_string(),
            received_amount: "0".to_string(),
            platform_fee: platform_fee.to_string(),
            operator_fee: operator_fee.to_string(),
            net_amount: net_amount.to_string(),
            fee_payer_mode: fee_payer_mode.to_string(),
            status: "pending".to_string(),
            confirmations: 0,
            expires_at,
            created_at: prow.get("created_at"),
        })
    }

    pub async fn list_payments(
        &self,
        tenant_id: Uuid,
        limit: i64,
    ) -> Result<Vec<PaymentRecord>, sqlx::Error> {
        let rows = sqlx::query(
            "SELECT p.id, p.project_id, p.chain_id, p.token_address, p.token_symbol, p.token_decimals,
                    d.deposit_address, d.order_id, p.base_amount, p.expected_amount, p.received_amount,
                    p.platform_fee, p.operator_fee, p.net_amount, p.fee_payer_mode, p.status, p.confirmations,
                    p.expires_at, p.created_at
             FROM payments p
             JOIN projects pr ON pr.id = p.project_id
             JOIN deposit_addresses d ON d.id = p.deposit_address_id
             WHERE pr.tenant_id = $1
             ORDER BY p.created_at DESC LIMIT $2",
        )
        .bind(tenant_id)
        .bind(limit.clamp(1, 200))
        .fetch_all(&self.pool)
        .await?;

        Ok(rows
            .into_iter()
            .map(|r| PaymentRecord {
                id: r.get("id"),
                project_id: r.get("project_id"),
                chain_id: r.get("chain_id"),
                token_address: r.get("token_address"),
                token_symbol: r.get("token_symbol"),
                token_decimals: r.get("token_decimals"),
                deposit_address: r.get("deposit_address"),
                order_id: r.get("order_id"),
                base_amount: r.get("base_amount"),
                expected_amount: r.get("expected_amount"),
                received_amount: r.get("received_amount"),
                platform_fee: r.get("platform_fee"),
                operator_fee: r.get("operator_fee"),
                net_amount: r.get("net_amount"),
                fee_payer_mode: r.get("fee_payer_mode"),
                status: r.get("status"),
                confirmations: r.get("confirmations"),
                expires_at: r.get("expires_at"),
                created_at: r.get("created_at"),
            })
            .collect())
    }

    pub async fn get_public_checkout(
        &self,
        payment_id: Uuid,
    ) -> Result<Option<PaymentRecord>, sqlx::Error> {
        let row = sqlx::query(
            "SELECT p.id, p.project_id, p.chain_id, p.token_address, p.token_symbol, p.token_decimals,
                    d.deposit_address, d.order_id, p.base_amount, p.expected_amount, p.received_amount,
                    p.platform_fee, p.operator_fee, p.net_amount, p.fee_payer_mode, p.status, p.confirmations,
                    p.expires_at, p.created_at
             FROM payments p
             JOIN deposit_addresses d ON d.id = p.deposit_address_id
             WHERE p.id = $1",
        )
        .bind(payment_id)
        .fetch_optional(&self.pool)
        .await?;

        Ok(row.map(|r| PaymentRecord {
            id: r.get("id"),
            project_id: r.get("project_id"),
            chain_id: r.get("chain_id"),
            token_address: r.get("token_address"),
            token_symbol: r.get("token_symbol"),
            token_decimals: r.get("token_decimals"),
            deposit_address: r.get("deposit_address"),
            order_id: r.get("order_id"),
            base_amount: r.get("base_amount"),
            expected_amount: r.get("expected_amount"),
            received_amount: r.get("received_amount"),
            platform_fee: r.get("platform_fee"),
            operator_fee: r.get("operator_fee"),
            net_amount: r.get("net_amount"),
            fee_payer_mode: r.get("fee_payer_mode"),
            status: r.get("status"),
            confirmations: r.get("confirmations"),
            expires_at: r.get("expires_at"),
            created_at: r.get("created_at"),
        }))
    }

    // -------------------------------------------------------------------------
    // Watcher (Block-Based Confirmations + Reorg Handling + Event Ledger)
    // -------------------------------------------------------------------------

    pub async fn get_last_processed_block(&self, chain_id: i64) -> Result<i64, sqlx::Error> {
        let row =
            sqlx::query("SELECT last_processed_block FROM chain_sync_state WHERE chain_id = $1")
                .bind(chain_id)
                .fetch_optional(&self.pool)
                .await?;
        Ok(row.map_or(0, |r| r.get("last_processed_block")))
    }

    pub async fn set_last_processed_block(
        &self,
        chain_id: i64,
        block: i64,
    ) -> Result<(), sqlx::Error> {
        sqlx::query(
            "INSERT INTO chain_sync_state (chain_id, last_processed_block, last_error, updated_at)
             VALUES ($1, $2, NULL, now())
             ON CONFLICT (chain_id) DO UPDATE SET
                last_processed_block = EXCLUDED.last_processed_block,
                last_error = NULL,
                updated_at = now()",
        )
        .bind(chain_id)
        .bind(block)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn record_chain_error(
        &self,
        chain_id: i64,
        err_msg: &str,
    ) -> Result<(), sqlx::Error> {
        sqlx::query(
            "INSERT INTO chain_sync_state (chain_id, last_processed_block, last_error, updated_at)
             VALUES ($1, 0, $2, now())
             ON CONFLICT (chain_id) DO UPDATE SET last_error = EXCLUDED.last_error, updated_at = now()",
        )
        .bind(chain_id)
        .bind(err_msg)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn get_chain_sync_row(
        &self,
        chain_id: i64,
    ) -> Result<(i64, Option<String>), sqlx::Error> {
        let row = sqlx::query(
            "SELECT last_processed_block, last_error FROM chain_sync_state WHERE chain_id = $1",
        )
        .bind(chain_id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map_or((0, None), |r| {
            (r.get("last_processed_block"), r.get("last_error"))
        }))
    }

    /// Keyset-paginated active + unswept-complete watched addresses so >1000/5000 invoices never starve.
    pub async fn list_watched_addresses_page(
        &self,
        chain_id: i64,
        after_address_lower: Option<&str>,
        limit: i64,
    ) -> Result<Vec<WatchedAddress>, sqlx::Error> {
        let rows = if let Some(after) = after_address_lower {
            sqlx::query(
                "SELECT DISTINCT lower(d.deposit_address) AS deposit_address
                 FROM deposit_addresses d
                 JOIN payments p ON p.deposit_address_id = d.id
                 WHERE d.chain_id = $1
                   AND p.status IN ('pending', 'scanning', 'confirming', 'complete', 'expired')
                   AND p.sweep_batch_id IS NULL
                   AND lower(d.deposit_address) > $2
                 ORDER BY deposit_address ASC
                 LIMIT $3",
            )
            .bind(chain_id)
            .bind(after)
            .bind(limit.clamp(1, 1000))
            .fetch_all(&self.pool)
            .await?
        } else {
            sqlx::query(
                "SELECT DISTINCT lower(d.deposit_address) AS deposit_address
                 FROM deposit_addresses d
                 JOIN payments p ON p.deposit_address_id = d.id
                 WHERE d.chain_id = $1
                   AND p.status IN ('pending', 'scanning', 'confirming', 'complete', 'expired')
                   AND p.sweep_batch_id IS NULL
                 ORDER BY deposit_address ASC
                 LIMIT $2",
            )
            .bind(chain_id)
            .bind(limit.clamp(1, 1000))
            .fetch_all(&self.pool)
            .await?
        };
        Ok(rows
            .into_iter()
            .map(|r| WatchedAddress {
                deposit_address: r.get("deposit_address"),
            })
            .collect())
    }

    pub async fn list_active_events_in_window(
        &self,
        chain_id: i64,
        from_block: i64,
        to_block: i64,
        addresses: &[String],
    ) -> Result<Vec<(String, i32, u64, String, String, u128)>, sqlx::Error> {
        if addresses.is_empty() {
            return Ok(Vec::new());
        }
        let lower_addrs: Vec<String> = addresses.iter().map(|a| a.to_lowercase()).collect();
        let rows = sqlx::query(
            "SELECT e.tx_hash, e.log_index, e.block_number, d.deposit_address, p.token_address, e.amount
             FROM deposit_events e
             JOIN payments p ON p.id = e.payment_id
             JOIN deposit_addresses d ON d.id = p.deposit_address_id
             WHERE e.chain_id = $1
               AND NOT e.removed
               AND p.sweep_batch_id IS NULL
               AND e.block_number >= $2 AND e.block_number <= $3
               AND lower(d.deposit_address) = ANY($4)",
        )
        .bind(chain_id)
        .bind(from_block)
        .bind(to_block)
        .bind(&lower_addrs)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|r| {
                let amount: u128 = r.get::<String, _>("amount").parse().unwrap_or(0);
                (
                    r.get::<String, _>("tx_hash"),
                    r.get::<i32, _>("log_index"),
                    r.get::<i64, _>("block_number").max(0) as u64,
                    r.get::<String, _>("deposit_address"),
                    r.get::<String, _>("token_address"),
                    amount,
                )
            })
            .collect())
    }

    pub async fn reconcile_confirmations_by_block(
        &self,
        chain_id: i64,
        latest_block: i64,
        required_confirmations: i64,
    ) -> Result<(), sqlx::Error> {
        let mut tx = self.pool.begin().await?;
        let rows = sqlx::query(RECONCILE_CONFIRMATIONS_SQL)
            .bind(chain_id)
            .fetch_all(&mut *tx)
            .await?;

        for r in rows {
            let pid: Uuid = r.get("id");
            let project_id: Uuid = r.get("project_id");
            let tenant_id: Uuid = r.get("tenant_id");
            let recv: String = r.get("received_amount");
            let token_address: String = r.get("token_address");
            let token_decimals: i16 = r.get("token_decimals");
            let max_block: i64 = r.get("max_block");
            let confs = (latest_block - max_block + 1).max(0);
            let done = confs >= required_confirmations;
            let changed = sqlx::query(
                "UPDATE payments SET confirmations = $2, status = $3, updated_at = now()
                 WHERE id = $1 AND status = 'confirming'",
            )
            .bind(pid)
            .bind(confs as i32)
            .bind(if done { "complete" } else { "confirming" })
            .execute(&mut *tx)
            .await?;

            if done && changed.rows_affected() > 0 {
                Self::write_audit_tx(
                    &mut tx,
                    tenant_id,
                    "payment.status_changed",
                    serde_json::json!({
                        "paymentId": pid,
                        "previousStatus": "confirming",
                        "status": "complete",
                        "chainId": chain_id,
                        "receivedAmount": recv.clone(),
                        "confirmations": confs
                    }),
                )
                .await?;
                sqlx::query("INSERT INTO webhook_deliveries (id, project_id, event_type, payload) VALUES ($1,$2,'payment.complete',$3)")
                    .bind(Uuid::new_v4())
                    .bind(project_id)
                    .bind(payment_webhook_payload(
                        "payment.complete",
                        pid,
                        chain_id,
                        &token_address,
                        token_decimals,
                        &recv,
                        confs,
                    ))
                    .execute(&mut *tx)
                    .await?;
            }
        }
        tx.commit().await?;
        Ok(())
    }

    // -------------------------------------------------------------------------
    // Full Tenant-Isolated Sweep Lifecycle (Queued -> Submitted -> Confirmed | Failed/Requeued)
    // -------------------------------------------------------------------------
}

#[cfg(test)]
mod tests;
