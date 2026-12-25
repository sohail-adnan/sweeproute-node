//! PostgreSQL repository for unified Merchant & Operator `sweeproute-node`.

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use sqlx::{postgres::PgPoolOptions, PgPool, Row};
use uuid::Uuid;

#[derive(Clone)]
pub struct NodeDb {
    pool: PgPool,
}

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
    pub totp_secret_hex: Option<String>,
    pub totp_enabled: bool,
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
    pub created_at: DateTime<Utc>,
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
    pub updated_at: DateTime<Utc>,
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
    pub expires_at: DateTime<Utc>,
    pub created_at: DateTime<Utc>,
}

impl NodeDb {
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

    pub async fn has_root_user(&self) -> Result<bool, sqlx::Error> {
        let row = sqlx::query("SELECT EXISTS(SELECT 1 FROM users WHERE role = 'root') AS present")
            .fetch_one(&self.pool)
            .await?;
        Ok(row.get("present"))
    }

    pub async fn create_initial_setup(
        &self,
        tenant_name: &str,
        mode: &str,
        operator_collector: &str,
        email: &str,
        password_hash: &str,
    ) -> Result<(TenantRecord, UserRow), sqlx::Error> {
        let mut tx = self.pool.begin().await?;
        let tenant_id = Uuid::new_v4();
        let user_id = Uuid::new_v4();

        sqlx::query(
            "INSERT INTO tenants (id, name, mode, operator_collector) VALUES ($1, $2, $3, $4)",
        )
        .bind(tenant_id)
        .bind(tenant_name)
        .bind(mode)
        .bind(operator_collector)
        .execute(&mut *tx)
        .await?;

        sqlx::query(
            "INSERT INTO users (id, tenant_id, email, password_hash, role) VALUES ($1, $2, $3, $4, 'root')",
        )
        .bind(user_id)
        .bind(tenant_id)
        .bind(email)
        .bind(password_hash)
        .execute(&mut *tx)
        .await?;

        tx.commit().await?;

        Ok((
            TenantRecord {
                id: tenant_id,
                name: tenant_name.to_string(),
                mode: mode.to_string(),
                operator_collector: operator_collector.to_string(),
            },
            UserRow {
                id: user_id,
                tenant_id,
                email: email.to_string(),
                password_hash: password_hash.to_string(),
                role: "root".to_string(),
                totp_secret_hex: None,
                totp_enabled: false,
            },
        ))
    }

    pub async fn find_user_by_email(&self, email: &str) -> Result<Option<UserRow>, sqlx::Error> {
        let row = sqlx::query(
            "SELECT id, tenant_id, email, password_hash, role, totp_secret_hex, totp_enabled
             FROM users WHERE lower(email) = lower($1)",
        )
        .bind(email)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map(|r| UserRow {
            id: r.get("id"),
            tenant_id: r.get("tenant_id"),
            email: r.get("email"),
            password_hash: r.get("password_hash"),
            role: r.get("role"),
            totp_secret_hex: r.get("totp_secret_hex"),
            totp_enabled: r.get("totp_enabled"),
        }))
    }

    pub async fn save_totp_secret(&self, user_id: Uuid, secret_hex: &str, enabled: bool) -> Result<(), sqlx::Error> {
        sqlx::query("UPDATE users SET totp_secret_hex = $2, totp_enabled = $3 WHERE id = $1")
            .bind(user_id)
            .bind(secret_hex)
            .bind(enabled)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn get_tenant(&self, tenant_id: Uuid) -> Result<Option<TenantRecord>, sqlx::Error> {
        let row = sqlx::query("SELECT id, name, mode, operator_collector FROM tenants WHERE id = $1")
            .bind(tenant_id)
            .fetch_optional(&self.pool)
            .await?;
        Ok(row.map(|r| TenantRecord {
            id: r.get("id"),
            name: r.get("name"),
            mode: r.get("mode"),
            operator_collector: r.get("operator_collector"),
        }))
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn create_project(
        &self,
        tenant_id: Uuid,
        name: &str,
        recipient_address: &str,
        fee_payer_mode: &str,
        webhook_url: Option<&str>,
        webhook_secret: &str,
        api_key_hash: &str,
        operator_fee_bps: i16,
    ) -> Result<ProjectRecord, sqlx::Error> {
        let id = Uuid::new_v4();
        let row = sqlx::query(
            "INSERT INTO projects (
                id, tenant_id, name, recipient_address, fee_payer_mode,
                webhook_url, webhook_secret, api_key_hash, operator_fee_bps
             ) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9)
             RETURNING id, tenant_id, name, recipient_address, fee_payer_mode,
                       webhook_url, operator_fee_bps, created_at",
        )
        .bind(id)
        .bind(tenant_id)
        .bind(name)
        .bind(recipient_address)
        .bind(fee_payer_mode)
        .bind(webhook_url)
        .bind(webhook_secret)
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

    pub async fn get_project(&self, tenant_id: Uuid, project_id: Uuid) -> Result<Option<ProjectRecord>, sqlx::Error> {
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
                       fee_status, contract_rate_bps, updated_at",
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
            updated_at: row.get("updated_at"),
        })
    }

    pub async fn list_sweep_settings(&self, project_id: Uuid) -> Result<Vec<SweepSettingRecord>, sqlx::Error> {
        let rows = sqlx::query(
            "SELECT id, project_id, chain_id, token_address, token_symbol, token_decimals,
                    address_activation_balance, min_sweep_amount, max_sweep_wait_secs,
                    fee_status, contract_rate_bps, updated_at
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
        base_amount: &str,
        expected_amount: &str,
        platform_fee: &str,
        operator_fee: &str,
        net_amount: &str,
        fee_payer_mode: &str,
        expires_minutes: i64,
    ) -> Result<PaymentRecord, sqlx::Error> {
        let mut tx = self.pool.begin().await?;
        let dep_row = sqlx::query(
            "INSERT INTO deposit_addresses (
                id, project_id, chain_id, order_id, order_id_bytes32, salt,
                recipient_address, operator_collector, deposit_address
             ) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9)
             ON CONFLICT (project_id, chain_id, order_id) DO UPDATE SET
                deposit_address = EXCLUDED.deposit_address
             RETURNING id",
        )
        .bind(Uuid::new_v4())
        .bind(project_id)
        .bind(chain_id)
        .bind(order_id)
        .bind(order_id_bytes32)
        .bind(salt)
        .bind(recipient_address)
        .bind(operator_collector)
        .bind(deposit_address)
        .fetch_one(&mut *tx)
        .await?;

        let deposit_id: Uuid = dep_row.get("id");
        let payment_id = Uuid::new_v4();
        let expires_at = Utc::now() + Duration::minutes(expires_minutes.clamp(5, 1440));

        let prow = sqlx::query(
            "INSERT INTO payments (
                id, project_id, deposit_address_id, chain_id, token_address, token_symbol, token_decimals,
                base_amount, expected_amount, platform_fee, operator_fee, net_amount, fee_payer_mode, expires_at
             ) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14)
             RETURNING created_at",
        )
        .bind(payment_id)
        .bind(project_id)
        .bind(deposit_id)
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
            expires_at,
            created_at: prow.get("created_at"),
        })
    }

    pub async fn list_payments(&self, tenant_id: Uuid, limit: i64) -> Result<Vec<PaymentRecord>, sqlx::Error> {
        let rows = sqlx::query(
            "SELECT p.id, p.project_id, p.chain_id, p.token_address, p.token_symbol, p.token_decimals,
                    d.deposit_address, d.order_id, p.base_amount, p.expected_amount, p.received_amount,
                    p.platform_fee, p.operator_fee, p.net_amount, p.fee_payer_mode, p.status, p.expires_at, p.created_at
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
                expires_at: r.get("expires_at"),
                created_at: r.get("created_at"),
            })
            .collect())
    }

    pub async fn get_public_checkout(&self, payment_id: Uuid) -> Result<Option<PaymentRecord>, sqlx::Error> {
        let row = sqlx::query(
            "SELECT p.id, p.project_id, p.chain_id, p.token_address, p.token_symbol, p.token_decimals,
                    d.deposit_address, d.order_id, p.base_amount, p.expected_amount, p.received_amount,
                    p.platform_fee, p.operator_fee, p.net_amount, p.fee_payer_mode, p.status, p.expires_at, p.created_at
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
            expires_at: r.get("expires_at"),
            created_at: r.get("created_at"),
        }))
    }
}

#[derive(Debug, Clone)]
pub struct WatchedAddress {
    pub deposit_address: String,
}

#[derive(Debug, Clone)]
pub struct SweepCandidate {
    pub payment_id: Uuid,
    pub deposit_address_id: Uuid,
    pub chain_id: i64,
    pub token_address: String,
    pub recipient_address: String,
    pub operator_collector: String,
    pub order_id_bytes32: String,
    pub received_amount: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SweepBatchRecord {
    pub id: Uuid,
    pub chain_id: i64,
    pub status: String,
    pub factory_address: Option<String>,
    pub calldata: Option<String>,
    pub total_gross: String,
    pub trigger_mode: String,
    pub tx_hash: Option<String>,
    pub item_count: i32,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone)]
pub struct WebhookJob {
    pub id: Uuid,
    pub event_type: String,
    pub payload: serde_json::Value,
    pub attempts: i32,
    pub webhook_url: Option<String>,
    pub webhook_secret: String,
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
    pub next_retry_at: DateTime<Utc>,
    pub delivered_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

impl NodeDb {
    pub async fn get_last_processed_block(&self, chain_id: i64) -> Result<i64, sqlx::Error> {
        let row = sqlx::query("SELECT last_processed_block FROM chain_sync_state WHERE chain_id = $1")
            .bind(chain_id)
            .fetch_optional(&self.pool)
            .await?;
        Ok(row.map(|r| r.get("last_processed_block")).unwrap_or(0))
    }

    pub async fn set_last_processed_block(&self, chain_id: i64, block: i64) -> Result<(), sqlx::Error> {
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

    pub async fn record_chain_error(&self, chain_id: i64, err_msg: &str) -> Result<(), sqlx::Error> {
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

    pub async fn get_chain_sync_row(&self, chain_id: i64) -> Result<(i64, Option<String>), sqlx::Error> {
        let row = sqlx::query("SELECT last_processed_block, last_error FROM chain_sync_state WHERE chain_id = $1")
            .bind(chain_id)
            .fetch_optional(&self.pool)
            .await?;
        Ok(row
            .map(|r| (r.get("last_processed_block"), r.get("last_error")))
            .unwrap_or((0, None)))
    }

    pub async fn list_watched_addresses(&self, chain_id: i64) -> Result<Vec<WatchedAddress>, sqlx::Error> {
        let rows = sqlx::query(
            "SELECT DISTINCT d.deposit_address
             FROM deposit_addresses d
             JOIN payments p ON p.deposit_address_id = d.id
             WHERE d.chain_id = $1 AND p.status IN ('pending', 'scanning', 'confirming')
             LIMIT 200",
        )
        .bind(chain_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|r| WatchedAddress { deposit_address: r.get("deposit_address") })
            .collect())
    }

    pub async fn expire_stale_payments(&self) -> Result<u64, sqlx::Error> {
        let mut tx = self.pool.begin().await?;
        let rows = sqlx::query(
            "UPDATE payments
             SET status = 'expired', updated_at = now()
             WHERE status = 'pending' AND expires_at < now()
             RETURNING id, project_id",
        )
        .fetch_all(&mut *tx)
        .await?;

        let count = rows.len() as u64;
        for r in rows {
            let pid: Uuid = r.get("id");
            let proj: Uuid = r.get("project_id");
            let payload = serde_json::json!({ "event": "payment.expired", "paymentId": pid });
            sqlx::query(
                "INSERT INTO webhook_deliveries (id, project_id, event_type, payload)
                 VALUES ($1, $2, 'payment.expired', $3)",
            )
            .bind(Uuid::new_v4())
            .bind(proj)
            .bind(payload)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(count)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn apply_deposit_log(
        &self,
        chain_id: i64,
        to_address: &str,
        token_address: &str,
        amount: u128,
        tx_hash: &str,
        log_index: i32,
        confirmations: u64,
        required_confirmations: u64,
    ) -> Result<bool, sqlx::Error> {
        let mut tx = self.pool.begin().await?;
        let row = sqlx::query(
            "SELECT p.id, p.project_id, p.expected_amount, p.received_amount, p.status
             FROM payments p
             JOIN deposit_addresses d ON d.id = p.deposit_address_id
             WHERE p.chain_id = $1
               AND lower(d.deposit_address) = lower($2)
               AND lower(p.token_address) = lower($3)
               AND p.status IN ('pending', 'scanning', 'confirming')
             ORDER BY p.created_at DESC LIMIT 1
             FOR UPDATE",
        )
        .bind(chain_id)
        .bind(to_address)
        .bind(token_address)
        .fetch_optional(&mut *tx)
        .await?;

        let Some(r) = row else {
            tx.commit().await?;
            return Ok(false);
        };

        let payment_id: Uuid = r.get("id");
        let project_id: Uuid = r.get("project_id");
        let expected: u128 = r.get::<String, _>("expected_amount").parse().unwrap_or(0);
        let prev_received: u128 = r.get::<String, _>("received_amount").parse().unwrap_or(0);
        let new_received = prev_received.saturating_add(amount);
        let next_status = crate::watcher::next_payment_status(
            new_received,
            expected,
            confirmations,
            required_confirmations,
        );

        let updated = sqlx::query(
            "UPDATE payments
             SET received_amount = $2,
                 status = $3,
                 tx_hash = $4,
                 log_index = $5,
                 confirmations = $6,
                 updated_at = now()
             WHERE id = $1 AND (tx_hash IS DISTINCT FROM $4 OR log_index IS DISTINCT FROM $5)",
        )
        .bind(payment_id)
        .bind(new_received.to_string())
        .bind(next_status)
        .bind(tx_hash)
        .bind(log_index)
        .bind(confirmations as i32)
        .execute(&mut *tx)
        .await;

        let changed = match updated {
            Ok(res) => res.rows_affected() > 0,
            Err(_) => {
                // Duplicate (chain_id, tx_hash, log_index) — idempotent skip.
                tx.rollback().await?;
                return Ok(false);
            }
        };

        if changed {
            let event_type = format!("payment.{next_status}");
            let payload = serde_json::json!({
                "event": event_type,
                "paymentId": payment_id,
                "chainId": chain_id,
                "txHash": tx_hash,
                "receivedAmount": new_received.to_string(),
                "expectedAmount": expected.to_string(),
                "confirmations": confirmations
            });
            sqlx::query(
                "INSERT INTO webhook_deliveries (id, project_id, event_type, payload)
                 VALUES ($1, $2, $3, $4)",
            )
            .bind(Uuid::new_v4())
            .bind(project_id)
            .bind(event_type)
            .bind(payload)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(changed)
    }

    pub async fn promote_confirming_payments(
        &self,
        chain_id: i64,
        required_confirmations: i32,
    ) -> Result<u64, sqlx::Error> {
        let mut tx = self.pool.begin().await?;
        let rows = sqlx::query(
            "UPDATE payments
             SET confirmations = confirmations + 1,
                 status = CASE WHEN confirmations + 1 >= $2 THEN 'complete' ELSE 'confirming' END,
                 updated_at = now()
             WHERE chain_id = $1 AND status = 'confirming'
             RETURNING id, project_id, status, received_amount",
        )
        .bind(chain_id)
        .bind(required_confirmations)
        .fetch_all(&mut *tx)
        .await?;

        let mut completed = 0u64;
        for r in rows {
            let status: String = r.get("status");
            if status == "complete" {
                completed += 1;
                let pid: Uuid = r.get("id");
                let proj: Uuid = r.get("project_id");
                let recv: String = r.get("received_amount");
                let payload = serde_json::json!({
                    "event": "payment.complete",
                    "paymentId": pid,
                    "chainId": chain_id,
                    "receivedAmount": recv
                });
                sqlx::query(
                    "INSERT INTO webhook_deliveries (id, project_id, event_type, payload)
                     VALUES ($1, $2, 'payment.complete', $3)",
                )
                .bind(Uuid::new_v4())
                .bind(proj)
                .bind(payload)
                .execute(&mut *tx)
                .await?;
            }
        }
        tx.commit().await?;
        Ok(completed)
    }

    pub async fn queue_due_sweep_batch(
        &self,
        chain_id: i64,
        factory_address: &str,
        tenant_filter: Option<Uuid>,
        manual: bool,
    ) -> Result<Option<SweepBatchRecord>, sqlx::Error> {
        let mut tx = self.pool.begin().await?;
        let rows = sqlx::query(
            "SELECT p.id AS payment_id, p.deposit_address_id, p.chain_id, p.token_address,
                    p.project_id, p.received_amount, p.expected_amount,
                    d.recipient_address, d.operator_collector, d.order_id_bytes32,
                    COALESCE(s.min_sweep_amount, '0') AS min_sweep_amount,
                    COALESCE(s.max_sweep_wait_secs, 21600) AS max_sweep_wait_secs,
                    s.last_swept_at
             FROM payments p
             JOIN deposit_addresses d ON d.id = p.deposit_address_id
             JOIN projects pr ON pr.id = p.project_id
             LEFT JOIN sweep_settings s
               ON s.project_id = p.project_id
              AND s.chain_id = p.chain_id
              AND lower(s.token_address) = lower(p.token_address)
             WHERE p.chain_id = $1
               AND p.status = 'complete'
               AND p.sweep_batch_id IS NULL
               AND ($2::uuid IS NULL OR pr.tenant_id = $2)
             ORDER BY p.created_at ASC
             LIMIT 50
             FOR UPDATE OF p SKIP LOCKED",
        )
        .bind(chain_id)
        .bind(tenant_filter)
        .fetch_all(&mut *tx)
        .await?;

        if rows.is_empty() {
            tx.commit().await?;
            return Ok(None);
        }

        let now = Utc::now();
        let mut candidates = Vec::new();
        for r in &rows {
            let recv_str: String = r.get("received_amount");
            let exp_str: String = r.get("expected_amount");
            let effective_str = if recv_str == "0" { exp_str } else { recv_str };
            let effective: u128 = effective_str.parse().unwrap_or(0);
            let min_amt: u128 = r.get::<String, _>("min_sweep_amount").parse().unwrap_or(0);
            let max_wait: i32 = r.get("max_sweep_wait_secs");
            let last_swept: Option<DateTime<Utc>> = r.get("last_swept_at");

            if crate::sweeper::should_trigger_sweep(
                effective,
                min_amt,
                i64::from(max_wait),
                last_swept,
                now,
                manual,
            ) {
                candidates.push(SweepCandidate {
                    payment_id: r.get("payment_id"),
                    deposit_address_id: r.get("deposit_address_id"),
                    chain_id: r.get("chain_id"),
                    token_address: r.get("token_address"),
                    recipient_address: r.get("recipient_address"),
                    operator_collector: r.get("operator_collector"),
                    order_id_bytes32: r.get("order_id_bytes32"),
                    received_amount: effective_str,
                });
            }
        }

        if candidates.is_empty() {
            tx.commit().await?;
            return Ok(None);
        }

        let Ok((calldata, total_gross)) = crate::sweeper::build_calldata_from_candidates(&candidates) else {
            tx.commit().await?;
            return Ok(None);
        };

        let batch_id = Uuid::new_v4();
        let trigger_mode = if manual { "manual" } else { "auto" };
        let item_count = candidates.len() as i32;

        let brow = sqlx::query(
            "INSERT INTO sweep_batches (id, chain_id, status, factory_address, calldata, total_gross, trigger_mode, item_count)
             VALUES ($1, $2, 'queued', $3, $4, $5, $6, $7)
             RETURNING created_at",
        )
        .bind(batch_id)
        .bind(chain_id)
        .bind(factory_address)
        .bind(&calldata)
        .bind(total_gross.to_string())
        .bind(trigger_mode)
        .bind(item_count)
        .fetch_one(&mut *tx)
        .await?;

        for c in &candidates {
            sqlx::query(
                "INSERT INTO sweep_items (id, batch_id, payment_id, deposit_address_id, chain_id, token_address, gross_amount)
                 VALUES ($1,$2,$3,$4,$5,$6,$7)",
            )
            .bind(Uuid::new_v4())
            .bind(batch_id)
            .bind(c.payment_id)
            .bind(c.deposit_address_id)
            .bind(c.chain_id)
            .bind(&c.token_address)
            .bind(&c.received_amount)
            .execute(&mut *tx)
            .await?;

            sqlx::query("UPDATE payments SET sweep_batch_id = $2, updated_at = now() WHERE id = $1")
                .bind(c.payment_id)
                .bind(batch_id)
                .execute(&mut *tx)
                .await?;
        }

        tx.commit().await?;
        Ok(Some(SweepBatchRecord {
            id: batch_id,
            chain_id,
            status: "queued".to_string(),
            factory_address: Some(factory_address.to_string()),
            calldata: Some(calldata),
            total_gross: total_gross.to_string(),
            trigger_mode: trigger_mode.to_string(),
            tx_hash: None,
            item_count,
            created_at: brow.get("created_at"),
        }))
    }

    pub async fn list_sweep_batches(&self, limit: i64) -> Result<Vec<SweepBatchRecord>, sqlx::Error> {
        let rows = sqlx::query(
            "SELECT id, chain_id, status, factory_address, calldata, total_gross, trigger_mode, tx_hash, item_count, created_at
             FROM sweep_batches ORDER BY created_at DESC LIMIT $1",
        )
        .bind(limit.clamp(1, 100))
        .fetch_all(&self.pool)
        .await?;

        Ok(rows
            .into_iter()
            .map(|r| SweepBatchRecord {
                id: r.get("id"),
                chain_id: r.get("chain_id"),
                status: r.get("status"),
                factory_address: r.get("factory_address"),
                calldata: r.get("calldata"),
                total_gross: r.get("total_gross"),
                trigger_mode: r.get("trigger_mode"),
                tx_hash: r.get("tx_hash"),
                item_count: r.get("item_count"),
                created_at: r.get("created_at"),
            })
            .collect())
    }

    pub async fn claim_due_webhooks(&self, limit: i64) -> Result<Vec<WebhookJob>, sqlx::Error> {
        let rows = sqlx::query(
            "SELECT w.id, w.event_type, w.payload, w.attempts, p.webhook_url, p.webhook_secret
             FROM webhook_deliveries w
             JOIN projects p ON p.id = w.project_id
             WHERE w.status = 'pending' AND w.next_retry_at <= now()
             ORDER BY w.created_at ASC
             LIMIT $1",
        )
        .bind(limit.clamp(1, 50))
        .fetch_all(&self.pool)
        .await?;

        Ok(rows
            .into_iter()
            .map(|r| WebhookJob {
                id: r.get("id"),
                event_type: r.get("event_type"),
                payload: r.get("payload"),
                attempts: r.get("attempts"),
                webhook_url: r.get("webhook_url"),
                webhook_secret: r.get("webhook_secret"),
            })
            .collect())
    }

    pub async fn mark_webhook_result(
        &self,
        id: Uuid,
        attempts: i32,
        ok: bool,
        http_status: Option<i32>,
        error_msg: Option<&str>,
    ) -> Result<(), sqlx::Error> {
        if ok {
            sqlx::query(
                "UPDATE webhook_deliveries
                 SET status = 'delivered', attempts = $2, last_http_status = $3,
                     last_error = NULL, delivered_at = now(), updated_at = now()
                 WHERE id = $1",
            )
            .bind(id)
            .bind(attempts)
            .bind(http_status)
            .execute(&self.pool)
            .await?;
        } else if attempts >= crate::webhooks::MAX_WEBHOOK_ATTEMPTS {
            sqlx::query(
                "UPDATE webhook_deliveries
                 SET status = 'failed', attempts = $2, last_http_status = $3,
                     last_error = $4, updated_at = now()
                 WHERE id = $1",
            )
            .bind(id)
            .bind(attempts)
            .bind(http_status)
            .bind(error_msg)
            .execute(&self.pool)
            .await?;
        } else {
            let delay = crate::webhooks::next_retry_delay_secs(attempts);
            let next_at = Utc::now() + Duration::seconds(delay);
            sqlx::query(
                "UPDATE webhook_deliveries
                 SET attempts = $2, last_http_status = $3, last_error = $4,
                     next_retry_at = $5, updated_at = now()
                 WHERE id = $1",
            )
            .bind(id)
            .bind(attempts)
            .bind(http_status)
            .bind(error_msg)
            .bind(next_at)
            .execute(&self.pool)
            .await?;
        }
        Ok(())
    }

    pub async fn list_webhook_deliveries(
        &self,
        tenant_id: Uuid,
        limit: i64,
    ) -> Result<Vec<WebhookDeliveryRecord>, sqlx::Error> {
        let rows = sqlx::query(
            "SELECT w.id, w.project_id, w.event_type, w.attempts, w.status,
                    w.last_http_status, w.last_error, w.next_retry_at, w.delivered_at, w.created_at
             FROM webhook_deliveries w
             JOIN projects p ON p.id = w.project_id
             WHERE p.tenant_id = $1
             ORDER BY w.created_at DESC LIMIT $2",
        )
        .bind(tenant_id)
        .bind(limit.clamp(1, 200))
        .fetch_all(&self.pool)
        .await?;

        Ok(rows
            .into_iter()
            .map(|r| WebhookDeliveryRecord {
                id: r.get("id"),
                project_id: r.get("project_id"),
                event_type: r.get("event_type"),
                attempts: r.get("attempts"),
                status: r.get("status"),
                last_http_status: r.get("last_http_status"),
                last_error: r.get("last_error"),
                next_retry_at: r.get("next_retry_at"),
                delivered_at: r.get("delivered_at"),
                created_at: r.get("created_at"),
            })
            .collect())
    }

    pub async fn retry_webhook(&self, tenant_id: Uuid, webhook_id: Uuid) -> Result<bool, sqlx::Error> {
        let res = sqlx::query(
            "UPDATE webhook_deliveries w
             SET status = 'pending', next_retry_at = now(), updated_at = now()
             FROM projects p
             WHERE w.id = $1 AND w.project_id = p.id AND p.tenant_id = $2",
        )
        .bind(webhook_id)
        .bind(tenant_id)
        .execute(&self.pool)
        .await?;
        Ok(res.rows_affected() > 0)
    }
}
