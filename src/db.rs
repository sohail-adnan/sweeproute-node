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
