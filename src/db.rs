//! Hardened PostgreSQL repository for unified Merchant & Operator `sweeproute-node`.

use serde::{Deserialize, Serialize};
use sqlx::{postgres::PgPoolOptions, PgPool, Row};
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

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

const RECORD_DEPOSIT_EVENT_SQL: &str = "INSERT INTO deposit_events
    (id, payment_id, chain_id, tx_hash, log_index, block_number, amount, removed)
    VALUES ($1,$2,$3,$4,$5,$6,$7,$8)
    ON CONFLICT (chain_id, tx_hash, log_index) DO UPDATE SET
        block_number = EXCLUDED.block_number,
        removed = EXCLUDED.removed
    WHERE deposit_events.payment_id = EXCLUDED.payment_id
      AND deposit_events.amount = EXCLUDED.amount
      AND (deposit_events.block_number IS DISTINCT FROM EXCLUDED.block_number
           OR deposit_events.removed IS DISTINCT FROM EXCLUDED.removed)
    RETURNING id";

const RECONCILE_CONFIRMATIONS_SQL: &str =
    "SELECT p.id, p.project_id, pr.tenant_id, p.received_amount,
        (SELECT MAX(e.block_number) FROM deposit_events e
         WHERE e.payment_id = p.id AND NOT e.removed) AS max_block
    FROM payments p
    JOIN projects pr ON pr.id = p.project_id
    WHERE p.chain_id = $1 AND p.status = 'confirming'
      AND EXISTS (SELECT 1 FROM deposit_events e
                  WHERE e.payment_id = p.id AND NOT e.removed)
    ORDER BY p.id
    FOR UPDATE OF p";

const CLAIM_DUE_SWEEP_PAYMENTS_SQL: &str =
    "SELECT p.id AS payment_id, p.project_id, p.deposit_address_id, p.chain_id, p.token_address,
        p.received_amount, d.recipient_address, d.operator_collector, d.order_id_bytes32,
        d.expected_decimals, d.flat_fee_usd_micros, d.platform_fee_bps, d.operator_fee_bps,
        d.min_gross_amount,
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
      AND pr.tenant_id = $2
    ORDER BY p.created_at ASC
    LIMIT 50
    FOR UPDATE OF p SKIP LOCKED";

const WRITE_AUDIT_TX_SQL: &str =
    "INSERT INTO audit_logs (tenant_id, action, details) VALUES ($1,$2,$3)";

fn canonical_tx_hash(tx_hash: &str) -> String {
    tx_hash.trim().to_ascii_lowercase()
}

fn is_reorg_downgrade(previous_status: &str, next_status: &str) -> bool {
    previous_status == "complete" && next_status != "complete"
}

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
    pub totp_secret_ref: Option<String>,
    pub totp_pending_secret_ref: Option<String>,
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
              p.webhook_url, p.webhook_secret_ref";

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

impl NodeDb {
    #[cfg(test)]
    pub(crate) fn connect_lazy(database_url: &str) -> Result<Self, sqlx::Error> {
        let pool = PgPoolOptions::new().connect_lazy(database_url)?;
        Ok(Self { pool })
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

    pub async fn list_tenant_ids(&self) -> Result<Vec<Uuid>, sqlx::Error> {
        let rows = sqlx::query("SELECT id FROM tenants ORDER BY created_at ASC")
            .fetch_all(&self.pool)
            .await?;
        Ok(rows.into_iter().map(|r| r.get("id")).collect())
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
            "INSERT INTO tenants (id, name, mode, operator_collector) VALUES ($1,$2,$3,$4)",
        )
        .bind(tenant_id)
        .bind(tenant_name)
        .bind(mode)
        .bind(operator_collector)
        .execute(&mut *tx)
        .await?;

        sqlx::query("INSERT INTO users (id, tenant_id, email, password_hash, role) VALUES ($1,$2,$3,$4,'root')")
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
                totp_secret_ref: None,
                totp_pending_secret_ref: None,
                totp_pending_expires_at: None,
                totp_enabled: false,
                last_totp_step: 0,
            },
        ))
    }

    pub async fn create_user(
        &self,
        tenant_id: Uuid,
        email: &str,
        password_hash: &str,
        role: &str,
    ) -> Result<Uuid, sqlx::Error> {
        let id = Uuid::new_v4();
        sqlx::query(
            "INSERT INTO users (id, tenant_id, email, password_hash, role) VALUES ($1,$2,$3,$4,$5)",
        )
        .bind(id)
        .bind(tenant_id)
        .bind(email)
        .bind(password_hash)
        .bind(role)
        .execute(&self.pool)
        .await?;
        Ok(id)
    }

    pub async fn find_user_by_email(&self, email: &str) -> Result<Option<UserRow>, sqlx::Error> {
        let row = sqlx::query(
            "SELECT id, tenant_id, email, password_hash, role, totp_secret_ref, totp_pending_secret_ref, totp_pending_expires_at, totp_enabled, last_totp_step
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
            totp_secret_ref: r.get("totp_secret_ref"),
            totp_pending_secret_ref: r.get("totp_pending_secret_ref"),
            totp_pending_expires_at: r.get("totp_pending_expires_at"),
            totp_enabled: r.get("totp_enabled"),
            last_totp_step: r.get("last_totp_step"),
        }))
    }

    /// Stores only the secret reference + fingerprint; the TOTP value itself
    /// lives in the secret provider (CONTRACTS.md C13). `None` clears 2FA.
    pub async fn save_totp_secret_ref(
        &self,
        user_id: Uuid,
        reference: Option<(&str, &str)>,
        enabled: bool,
    ) -> Result<(), sqlx::Error> {
        let (secret_ref, fingerprint) = match reference {
            Some((r, f)) => (Some(r), Some(f)),
            None => (None, None),
        };
        sqlx::query(
            "UPDATE users SET totp_secret_ref = $2, totp_secret_fingerprint = $3,
                              totp_secret_hex = NULL, totp_enabled = $4,
                              totp_pending_secret_ref = NULL,
                              totp_pending_secret_fingerprint = NULL,
                              totp_pending_expires_at = NULL
             WHERE id = $1",
        )
        .bind(user_id)
        .bind(secret_ref)
        .bind(fingerprint)
        .bind(enabled)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Stages a pending TOTP replacement: reference + fingerprint + expiry
    /// only (C13); the active secret stays enabled and valid until promotion.
    pub async fn stage_totp_pending_secret_ref(
        &self,
        user_id: Uuid,
        reference: &str,
        fingerprint: &str,
    ) -> Result<(), sqlx::Error> {
        sqlx::query(
            "UPDATE users SET totp_pending_secret_ref = $2,
                              totp_pending_secret_fingerprint = $3,
                              totp_pending_expires_at = now() + interval '10 minutes'
             WHERE id = $1",
        )
        .bind(user_id)
        .bind(reference)
        .bind(fingerprint)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Atomically promotes the pending secret and claims the TOTP step.
    /// Bound to the exact pending reference the caller verified, unexpired,
    /// and a step newer than any already claimed: concurrent or replayed
    /// promotion affects zero rows and returns false.
    pub async fn promote_totp_pending_secret_ref(
        &self,
        user_id: Uuid,
        expected_pending_ref: &str,
        step: i64,
    ) -> Result<bool, sqlx::Error> {
        let res = sqlx::query(PROMOTE_TOTP_PENDING_SQL)
            .bind(user_id)
            .bind(expected_pending_ref)
            .bind(step)
            .execute(&self.pool)
            .await?;
        Ok(res.rows_affected() > 0)
    }

    /// Legacy sealed values still in the database, for the one-time startup
    /// move into the secret provider. Empty after migration.
    pub async fn list_legacy_totp_secrets(&self) -> Result<Vec<(Uuid, String)>, sqlx::Error> {
        let rows = sqlx::query(
            "SELECT id, totp_secret_hex FROM users
             WHERE totp_secret_hex IS NOT NULL AND totp_secret_hex <> ''",
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|r| (r.get("id"), r.get("totp_secret_hex")))
            .collect())
    }

    pub async fn list_legacy_webhook_secrets(&self) -> Result<Vec<(Uuid, String)>, sqlx::Error> {
        let rows = sqlx::query(
            "SELECT id, webhook_secret FROM projects
             WHERE webhook_secret IS NOT NULL AND webhook_secret <> ''",
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|r| (r.get("id"), r.get("webhook_secret")))
            .collect())
    }

    pub async fn apply_totp_secret_ref_and_wipe(
        &self,
        user_id: Uuid,
        reference: &str,
        fingerprint: &str,
    ) -> Result<(), sqlx::Error> {
        sqlx::query(
            "UPDATE users SET totp_secret_ref = $2, totp_secret_fingerprint = $3,
                              totp_secret_hex = NULL
             WHERE id = $1",
        )
        .bind(user_id)
        .bind(reference)
        .bind(fingerprint)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn apply_webhook_secret_ref_and_wipe(
        &self,
        project_id: Uuid,
        reference: &str,
        fingerprint: &str,
    ) -> Result<(), sqlx::Error> {
        sqlx::query(
            "UPDATE projects SET webhook_secret_ref = $2, webhook_secret_fingerprint = $3,
                                 webhook_secret = ''
             WHERE id = $1",
        )
        .bind(project_id)
        .bind(reference)
        .bind(fingerprint)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Atomically claims a TOTP step. Returns false when the step was
    /// already claimed (concurrent replay): exactly one caller wins.
    /// Callers must reject on false, not ignore it.
    pub async fn update_last_totp_step(
        &self,
        user_id: Uuid,
        step: i64,
    ) -> Result<bool, sqlx::Error> {
        let res = sqlx::query(
            "UPDATE users SET last_totp_step = $2 WHERE id = $1 AND last_totp_step < $2",
        )
        .bind(user_id)
        .bind(step)
        .execute(&self.pool)
        .await?;
        Ok(res.rows_affected() > 0)
    }

    pub async fn get_tenant(&self, tenant_id: Uuid) -> Result<Option<TenantRecord>, sqlx::Error> {
        let row =
            sqlx::query("SELECT id, name, mode, operator_collector FROM tenants WHERE id = $1")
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

    // ---- Refresh-token rotation / replay revocation (issue #30) ----

    /// Creates a session family holding one refresh token (hash only).
    pub async fn create_refresh_family(
        &self,
        tenant_id: Uuid,
        user_id: Uuid,
        token_hash: &str,
        ttl_days: i64,
    ) -> Result<Uuid, sqlx::Error> {
        let family_id = Uuid::new_v4();
        let expires_at = OffsetDateTime::now_utc() + Duration::days(ttl_days);
        let mut tx = self.pool.begin().await?;
        sqlx::query(
            "INSERT INTO refresh_token_families (id, tenant_id, user_id, expires_at)
             VALUES ($1,$2,$3,$4)",
        )
        .bind(family_id)
        .bind(tenant_id)
        .bind(user_id)
        .bind(expires_at)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT INTO refresh_tokens (id, family_id, token_hash, expires_at)
             VALUES ($1,$2,$3,$4)",
        )
        .bind(Uuid::new_v4())
        .bind(family_id)
        .bind(token_hash)
        .bind(expires_at)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(family_id)
    }

    /// Atomically rotates a refresh token. The row lock serialises concurrent
    /// presentations of the same token: exactly one rotates; a later
    /// presentation of an already-rotated token is replay and revokes the
    /// whole family (plus an audit row) in the same transaction.
    pub async fn rotate_refresh_token(
        &self,
        presented_hash: &str,
        new_token_hash: &str,
    ) -> Result<RefreshRotate, sqlx::Error> {
        let mut tx = self.pool.begin().await?;
        let row = sqlx::query(
            "SELECT rt.id AS token_id, rt.family_id, rt.used_at, rt.expires_at AS token_expires_at,
                    f.tenant_id, f.user_id, f.expires_at AS family_expires_at, f.revoked_at,
                    u.email, u.role, u.totp_enabled
             FROM refresh_tokens rt
             JOIN refresh_token_families f ON f.id = rt.family_id
             JOIN users u ON u.id = f.user_id
             WHERE rt.token_hash = $1
             FOR UPDATE OF rt, f",
        )
        .bind(presented_hash)
        .fetch_optional(&mut *tx)
        .await?;
        let Some(row) = row else {
            tx.rollback().await?;
            return Ok(RefreshRotate::Invalid);
        };
        let family_id: Uuid = row.get("family_id");
        let tenant_id: Uuid = row.get("tenant_id");
        let user_id: Uuid = row.get("user_id");
        if row.get::<Option<OffsetDateTime>, _>("revoked_at").is_some() {
            tx.rollback().await?;
            return Ok(RefreshRotate::Invalid);
        }
        if row.get::<Option<OffsetDateTime>, _>("used_at").is_some() {
            // Replay of a rotated token: revoke the entire family.
            sqlx::query(
                "UPDATE refresh_token_families
                 SET revoked_at = now(), revoke_reason = 'refresh_replay'
                 WHERE id = $1 AND revoked_at IS NULL",
            )
            .bind(family_id)
            .execute(&mut *tx)
            .await?;
            sqlx::query(
                "INSERT INTO audit_logs (tenant_id, user_id, action, details)
                 VALUES ($1,$2,'auth.refresh_replay_revoked',$3)",
            )
            .bind(tenant_id)
            .bind(user_id)
            .bind(serde_json::json!({ "familyId": family_id }))
            .execute(&mut *tx)
            .await?;
            tx.commit().await?;
            return Ok(RefreshRotate::Replay);
        }
        let now = OffsetDateTime::now_utc();
        let family_expires_at: OffsetDateTime = row.get("family_expires_at");
        if row.get::<OffsetDateTime, _>("token_expires_at") <= now || family_expires_at <= now {
            tx.rollback().await?;
            return Ok(RefreshRotate::Invalid);
        }
        sqlx::query("UPDATE refresh_tokens SET used_at = now() WHERE id = $1")
            .bind(row.get::<Uuid, _>("token_id"))
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "INSERT INTO refresh_tokens (id, family_id, token_hash, expires_at)
             VALUES ($1,$2,$3,$4)",
        )
        .bind(Uuid::new_v4())
        .bind(family_id)
        .bind(new_token_hash)
        .bind(family_expires_at)
        .execute(&mut *tx)
        .await?;
        let session = RefreshSession {
            family_id,
            tenant_id,
            user_id,
            email: row.get("email"),
            role: row.get("role"),
            totp_enabled: row.get("totp_enabled"),
        };
        tx.commit().await?;
        Ok(RefreshRotate::Rotated(session))
    }

    /// True only while the family exists, belongs to the user, is unrevoked
    /// and unexpired. Checked on every authenticated request so family
    /// revocation also kills already-issued access tokens.
    pub async fn session_family_active(&self, family_id: Uuid, user_id: Uuid) -> bool {
        sqlx::query(
            "SELECT EXISTS(SELECT 1 FROM refresh_token_families
                           WHERE id = $1 AND user_id = $2
                             AND revoked_at IS NULL AND expires_at > now()) AS present",
        )
        .bind(family_id)
        .bind(user_id)
        .fetch_one(&self.pool)
        .await
        .is_ok_and(|r| r.get::<bool, _>("present"))
    }

    pub async fn revoke_refresh_family(&self, family_id: Uuid, reason: &str) {
        let _ = sqlx::query(
            "UPDATE refresh_token_families SET revoked_at = now(), revoke_reason = $2
             WHERE id = $1 AND revoked_at IS NULL",
        )
        .bind(family_id)
        .bind(reason)
        .execute(&self.pool)
        .await;
    }

    pub async fn revoke_refresh_family_by_token(&self, token_hash: &str, reason: &str) {
        let _ = sqlx::query(
            "UPDATE refresh_token_families SET revoked_at = now(), revoke_reason = $2
             WHERE revoked_at IS NULL
               AND id = (SELECT family_id FROM refresh_tokens WHERE token_hash = $1)",
        )
        .bind(token_hash)
        .bind(reason)
        .execute(&self.pool)
        .await;
    }

    pub async fn write_audit(
        &self,
        tenant_id: Uuid,
        user_id: Option<Uuid>,
        action: &str,
        details: serde_json::Value,
    ) -> Result<(), sqlx::Error> {
        sqlx::query(
            "INSERT INTO audit_logs (tenant_id, user_id, action, details) VALUES ($1,$2,$3,$4)",
        )
        .bind(tenant_id)
        .bind(user_id)
        .bind(action)
        .bind(details)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    async fn write_audit_tx(
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        tenant_id: Uuid,
        action: &str,
        details: serde_json::Value,
    ) -> Result<(), sqlx::Error> {
        sqlx::query(WRITE_AUDIT_TX_SQL)
            .bind(tenant_id)
            .bind(action)
            .bind(details)
            .execute(&mut **tx)
            .await?;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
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

    pub async fn expire_stale_payments(&self) -> Result<u64, sqlx::Error> {
        let mut tx = self.pool.begin().await?;
        let rows = sqlx::query(
            "WITH due AS (
                 SELECT id, status FROM payments
                 WHERE status IN ('pending', 'scanning') AND expires_at < now()
                 FOR UPDATE
             )
             UPDATE payments p SET status = 'expired', updated_at = now()
             FROM due, projects pr
             WHERE p.id = due.id AND pr.id = p.project_id
             RETURNING p.id, p.project_id, pr.tenant_id, due.status AS previous_status",
        )
        .fetch_all(&mut *tx)
        .await?;
        for r in &rows {
            let pid: Uuid = r.get("id");
            let proj: Uuid = r.get("project_id");
            let tenant_id: Uuid = r.get("tenant_id");
            let previous_status: String = r.get("previous_status");
            sqlx::query("INSERT INTO webhook_deliveries (id, project_id, event_type, payload) VALUES ($1,$2,'payment.expired',$3)")
                .bind(Uuid::new_v4())
                .bind(proj)
                .bind(serde_json::json!({ "event": "payment.expired", "paymentId": pid }))
                .execute(&mut *tx)
                .await?;
            Self::write_audit_tx(
                &mut tx,
                tenant_id,
                "payment.status_changed",
                serde_json::json!({
                    "paymentId": pid,
                    "previousStatus": previous_status,
                    "status": "expired"
                }),
            )
            .await?;
        }
        tx.commit().await?;
        Ok(rows.len() as u64)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn apply_deposit_event(
        &self,
        chain_id: i64,
        to_address: &str,
        token_address: &str,
        amount: u128,
        tx_hash: &str,
        log_index: i32,
        block_number: i64,
        removed: bool,
        latest_block: i64,
        required_confirmations: u64,
    ) -> Result<(), sqlx::Error> {
        let normalized_tx_hash = canonical_tx_hash(tx_hash);
        let mut tx = self.pool.begin().await?;
        let prow = sqlx::query(
            "SELECT p.id, p.project_id, pr.tenant_id, p.expected_amount, p.status
             FROM payments p
             JOIN deposit_addresses d ON d.id = p.deposit_address_id
             JOIN projects pr ON pr.id = p.project_id
             WHERE p.chain_id = $1
               AND lower(d.deposit_address) = lower($2)
               AND lower(p.token_address) = lower($3)
               AND p.sweep_batch_id IS NULL
             ORDER BY p.created_at DESC LIMIT 1
             FOR UPDATE",
        )
        .bind(chain_id)
        .bind(to_address)
        .bind(token_address)
        .fetch_optional(&mut *tx)
        .await?;

        let Some(r) = prow else {
            tx.commit().await?;
            return Ok(());
        };

        let payment_id: Uuid = r.get("id");
        let project_id: Uuid = r.get("project_id");
        let tenant_id: Uuid = r.get("tenant_id");
        let expected: u128 = r.get::<String, _>("expected_amount").parse().unwrap_or(0);
        let prev_status: String = r.get("status");

        let event_write = sqlx::query(RECORD_DEPOSIT_EVENT_SQL)
            .bind(Uuid::new_v4())
            .bind(payment_id)
            .bind(chain_id)
            .bind(&normalized_tx_hash)
            .bind(log_index)
            .bind(block_number)
            .bind(amount.to_string())
            .bind(removed)
            .fetch_optional(&mut *tx)
            .await?;
        if event_write.is_none() {
            let existing = sqlx::query(
                "SELECT payment_id, amount FROM deposit_events
                 WHERE chain_id = $1 AND tx_hash = $2 AND log_index = $3",
            )
            .bind(chain_id)
            .bind(&normalized_tx_hash)
            .bind(log_index)
            .fetch_optional(&mut *tx)
            .await?;
            let Some(existing) = existing else {
                tx.rollback().await?;
                return Err(sqlx::Error::Protocol(
                    "deposit event conflict disappeared during recording".to_string(),
                ));
            };
            let existing_payment: Uuid = existing.get("payment_id");
            let existing_amount: String = existing.get("amount");
            if existing_payment != payment_id || existing_amount != amount.to_string() {
                tx.rollback().await?;
                return Err(sqlx::Error::Protocol(
                    "deposit event key conflicts with a different payment or amount".to_string(),
                ));
            }
        } else {
            Self::write_audit_tx(
                &mut tx,
                tenant_id,
                if removed {
                    "payment.deposit_event_removed"
                } else {
                    "payment.deposit_event_recorded"
                },
                serde_json::json!({
                    "paymentId": payment_id,
                    "chainId": chain_id,
                    "txHash": normalized_tx_hash,
                    "logIndex": log_index,
                    "blockNumber": block_number,
                    "amount": amount.to_string(),
                    "removed": removed
                }),
            )
            .await?;
        }

        // Recompute exact received sum & oldest/newest block from active (non-removed) events.
        let evs = sqlx::query(
            "SELECT amount, block_number FROM deposit_events WHERE payment_id = $1 AND NOT removed",
        )
        .bind(payment_id)
        .fetch_all(&mut *tx)
        .await?;

        let mut total: u128 = 0;
        let mut max_block: i64 = 0;
        for ev in &evs {
            total = total.saturating_add(ev.get::<String, _>("amount").parse().unwrap_or(0));
            let b: i64 = ev.get("block_number");
            if b > max_block {
                max_block = b;
            }
        }
        let confs: u64 = if max_block > 0 && latest_block >= max_block {
            (latest_block - max_block + 1) as u64
        } else {
            0
        };
        let next_status =
            crate::watcher::next_payment_status(total, expected, confs, required_confirmations);

        sqlx::query(
            "UPDATE payments
             SET received_amount = $2, status = $3, confirmations = $4, tx_hash = $5, log_index = $6, updated_at = now()
             WHERE id = $1",
        )
        .bind(payment_id)
        .bind(total.to_string())
        .bind(next_status)
        .bind(confs as i32)
        .bind(&normalized_tx_hash)
        .bind(log_index)
        .execute(&mut *tx)
        .await?;

        if next_status != prev_status {
            let ev_type = format!("payment.{next_status}");
            let reorged = is_reorg_downgrade(&prev_status, next_status);
            Self::write_audit_tx(
                &mut tx,
                tenant_id,
                "payment.status_changed",
                serde_json::json!({
                    "paymentId": payment_id,
                    "previousStatus": prev_status,
                    "status": next_status,
                    "chainId": chain_id,
                    "txHash": normalized_tx_hash,
                    "receivedAmount": total.to_string(),
                    "confirmations": confs,
                    "reorged": reorged
                }),
            )
            .await?;
            sqlx::query("INSERT INTO webhook_deliveries (id, project_id, event_type, payload) VALUES ($1,$2,$3,$4)")
                .bind(Uuid::new_v4())
                .bind(project_id)
                .bind(&ev_type)
                .bind(serde_json::json!({
                    "event": ev_type,
                    "paymentId": payment_id,
                    "chainId": chain_id,
                    "txHash": normalized_tx_hash,
                    "receivedAmount": total.to_string(),
                    "confirmations": confs,
                    "previousStatus": prev_status,
                    "reorged": reorged
                }))
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        Ok(())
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
                    .bind(serde_json::json!({
                        "event": "payment.complete",
                        "paymentId": pid,
                        "chainId": chain_id,
                        "receivedAmount": recv,
                        "confirmations": confs
                    }))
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

    pub async fn queue_due_sweep_batch(
        &self,
        chain_id: i64,
        factory_address: &str,
        tenant_id: Uuid,
        manual: bool,
    ) -> Result<Option<SweepBatchRecord>, sqlx::Error> {
        let mut tx = self.pool.begin().await?;
        let rows = sqlx::query(CLAIM_DUE_SWEEP_PAYMENTS_SQL)
            .bind(chain_id)
            .bind(tenant_id)
            .fetch_all(&mut *tx)
            .await?;

        let now = OffsetDateTime::now_utc();
        let mut candidates = Vec::new();
        for r in &rows {
            let recv_str: String = r.get("received_amount");
            let recv: u128 = recv_str.parse().unwrap_or(0);
            let min_amt: u128 = r.get::<String, _>("min_sweep_amount").parse().unwrap_or(0);
            let max_wait: i32 = r.get("max_sweep_wait_secs");
            let last_swept: Option<OffsetDateTime> = r.get("last_swept_at");
            if crate::sweeper::should_trigger_sweep(
                recv,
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
                    expected_decimals: r.get("expected_decimals"),
                    flat_fee_usd_micros: r.get("flat_fee_usd_micros"),
                    platform_fee_bps: r.get("platform_fee_bps"),
                    operator_fee_bps: r.get("operator_fee_bps"),
                    min_gross_amount: r.get("min_gross_amount"),
                    recipient_address: r.get("recipient_address"),
                    operator_collector: r.get("operator_collector"),
                    order_id_bytes32: r.get("order_id_bytes32"),
                    received_amount: recv_str,
                });
            }
        }

        if candidates.is_empty() {
            tx.commit().await?;
            return Ok(None);
        }

        let Ok((calldata, total_gross)) =
            crate::sweeper::build_calldata_from_candidates(&candidates)
        else {
            tx.commit().await?;
            return Ok(None);
        };

        let batch_id = Uuid::new_v4();
        let trigger_mode = if manual { "manual" } else { "auto" };
        let item_count = candidates.len() as i32;

        let brow = sqlx::query(
            "INSERT INTO sweep_batches (id, tenant_id, chain_id, status, factory_address, calldata, total_gross, trigger_mode, item_count, idempotency_key)
             VALUES ($1,$2,$3,'queued',$4,$5,$6,$7,$8,$9)
             RETURNING created_at",
        )
        .bind(batch_id)
        .bind(tenant_id)
        .bind(chain_id)
        .bind(factory_address)
        .bind(&calldata)
        .bind(total_gross.to_string())
        .bind(trigger_mode)
        .bind(item_count)
        .bind(batch_id.to_string())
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

            sqlx::query(
                "UPDATE payments SET sweep_batch_id = $2, updated_at = now() WHERE id = $1",
            )
            .bind(c.payment_id)
            .bind(batch_id)
            .execute(&mut *tx)
            .await?;
        }

        Self::write_audit_tx(
            &mut tx,
            tenant_id,
            "sweep.claimed",
            serde_json::json!({
                "batchId": batch_id,
                "chainId": chain_id,
                "paymentIds": candidates.iter().map(|c| c.payment_id).collect::<Vec<_>>(),
                "itemCount": item_count,
                "triggerMode": trigger_mode
            }),
        )
        .await?;

        tx.commit().await?;
        Ok(Some(SweepBatchRecord {
            id: batch_id,
            tenant_id: Some(tenant_id),
            chain_id,
            status: "queued".to_string(),
            factory_address: Some(factory_address.to_string()),
            calldata: Some(calldata),
            total_gross: total_gross.to_string(),
            trigger_mode: trigger_mode.to_string(),
            tx_hash: None,
            item_count,
            confirmed_at: None,
            created_at: brow.get("created_at"),
        }))
    }

    pub async fn list_sweep_batches(
        &self,
        tenant_id: Uuid,
        limit: i64,
    ) -> Result<Vec<SweepBatchRecord>, sqlx::Error> {
        let rows = sqlx::query(
            "SELECT id, tenant_id, chain_id, status, factory_address, calldata, total_gross,
                    trigger_mode, tx_hash, item_count, confirmed_at, created_at
             FROM sweep_batches WHERE tenant_id = $1 ORDER BY created_at DESC LIMIT $2",
        )
        .bind(tenant_id)
        .bind(limit.clamp(1, 100))
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|r| SweepBatchRecord {
                id: r.get("id"),
                tenant_id: r.get("tenant_id"),
                chain_id: r.get("chain_id"),
                status: r.get("status"),
                factory_address: r.get("factory_address"),
                calldata: r.get("calldata"),
                total_gross: r.get("total_gross"),
                trigger_mode: r.get("trigger_mode"),
                tx_hash: r.get("tx_hash"),
                item_count: r.get("item_count"),
                confirmed_at: r.get("confirmed_at"),
                created_at: r.get("created_at"),
            })
            .collect())
    }

    /// Enqueues exactly one deduped webhook delivery per project in a sweep
    /// batch, inside the caller's transaction, so the event exists if and
    /// only if the batch transition commits. `dedupe_suffix` distinguishes
    /// repeatable transitions (e.g. resubmission with a new tx hash).
    async fn enqueue_sweep_webhooks(
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        batch_id: Uuid,
        event_type: &str,
        payload: serde_json::Value,
        dedupe_suffix: &str,
    ) -> Result<(), sqlx::Error> {
        sqlx::query(
            "INSERT INTO webhook_deliveries (id, project_id, event_type, payload, dedupe_key)
             SELECT gen_random_uuid(), sp.project_id, $2,
                    $3::jsonb || jsonb_build_object('projectId', sp.project_id),
                    $2 || ':' || $1::text || ':' || sp.project_id::text || ':' || $4
             FROM (SELECT DISTINCT p.project_id
                   FROM sweep_items i JOIN payments p ON p.id = i.payment_id
                   WHERE i.batch_id = $1) sp
             ON CONFLICT (dedupe_key) WHERE dedupe_key IS NOT NULL DO NOTHING",
        )
        .bind(batch_id)
        .bind(event_type)
        .bind(payload)
        .bind(dedupe_suffix)
        .execute(&mut **tx)
        .await?;
        Ok(())
    }

    pub async fn mark_batch_submitted(
        &self,
        tenant_id: Uuid,
        batch_id: Uuid,
        tx_hash: &str,
    ) -> Result<bool, sqlx::Error> {
        let mut tx = self.pool.begin().await?;
        let current = sqlx::query(
            "SELECT status, tx_hash FROM sweep_batches WHERE id = $1 AND tenant_id = $2 FOR UPDATE",
        )
        .bind(batch_id)
        .bind(tenant_id)
        .fetch_optional(&mut *tx)
        .await?;
        let Some(current) = current else {
            tx.rollback().await?;
            return Ok(false);
        };
        let current_status: String = current.get("status");
        let current_hash: Option<String> = current.get("tx_hash");
        let clean_hash = canonical_tx_hash(tx_hash);
        if current_status == "submitted"
            && current_hash
                .as_deref()
                .is_some_and(|stored| stored.eq_ignore_ascii_case(&clean_hash))
        {
            tx.commit().await?;
            return Ok(true);
        }
        if current_status != "queued" {
            tx.rollback().await?;
            return Ok(false);
        }
        let res = sqlx::query(
            "UPDATE sweep_batches SET status = 'submitted', tx_hash = $3, updated_at = now()
             WHERE id = $1 AND tenant_id = $2 AND status = 'queued'",
        )
        .bind(batch_id)
        .bind(tenant_id)
        .bind(&clean_hash)
        .execute(&mut *tx)
        .await?;
        if res.rows_affected() == 0 {
            tx.rollback().await?;
            return Ok(false);
        }
        Self::write_audit_tx(
            &mut tx,
            tenant_id,
            "sweep.submitted",
            serde_json::json!({ "batchId": batch_id, "txHash": clean_hash }),
        )
        .await?;
        Self::enqueue_sweep_webhooks(
            &mut tx,
            batch_id,
            "sweep.submitted",
            serde_json::json!({ "event": "sweep.submitted", "batchId": batch_id, "txHash": clean_hash }),
            &clean_hash,
        )
        .await?;
        tx.commit().await?;
        Ok(true)
    }

    pub async fn mark_batch_confirmed(
        &self,
        tenant_id: Uuid,
        batch_id: Uuid,
        tx_hash: Option<&str>,
    ) -> Result<bool, sqlx::Error> {
        let Some(clean_tx) = tx_hash
            .map(|s| s.trim().to_lowercase())
            .filter(|s| !s.is_empty())
        else {
            return Ok(false);
        };
        let mut tx = self.pool.begin().await?;
        let res = sqlx::query(
            "UPDATE sweep_batches
             SET status = 'confirmed', confirmed_at = now(), updated_at = now()
             WHERE id = $1 AND tenant_id = $2 AND status = 'submitted' AND lower(tx_hash) = lower($3)",
        )
        .bind(batch_id)
        .bind(tenant_id)
        .bind(&clean_tx)
        .execute(&mut *tx)
        .await?;

        if res.rows_affected() == 0 {
            tx.rollback().await?;
            return Ok(false);
        }

        sqlx::query(
            "UPDATE payments SET swept_at = now(), updated_at = now() WHERE sweep_batch_id = $1",
        )
        .bind(batch_id)
        .execute(&mut *tx)
        .await?;
        sqlx::query("UPDATE sweep_items SET status = 'swept' WHERE batch_id = $1")
            .bind(batch_id)
            .execute(&mut *tx)
            .await?;
        // Update last_swept_at so SmartSweep max_sweep_wait_secs works accurately!
        sqlx::query(
            "UPDATE sweep_settings s
             SET last_swept_at = now()
             FROM sweep_items i
             JOIN payments p ON p.id = i.payment_id
             WHERE i.batch_id = $1
               AND s.project_id = p.project_id
               AND s.chain_id = i.chain_id
               AND lower(s.token_address) = lower(i.token_address)",
        )
        .bind(batch_id)
        .execute(&mut *tx)
        .await?;
        let brow = sqlx::query("SELECT chain_id, tx_hash FROM sweep_batches WHERE id = $1")
            .bind(batch_id)
            .fetch_one(&mut *tx)
            .await?;
        Self::write_audit_tx(
            &mut tx,
            tenant_id,
            "sweep.confirmed",
            serde_json::json!({
                "batchId": batch_id,
                "chainId": brow.get::<i64, _>("chain_id"),
                "txHash": brow.get::<Option<String>, _>("tx_hash")
            }),
        )
        .await?;
        Self::enqueue_sweep_webhooks(
            &mut tx,
            batch_id,
            "sweep.confirmed",
            serde_json::json!({
                "event": "sweep.confirmed",
                "batchId": batch_id,
                "chainId": brow.get::<i64, _>("chain_id"),
                "txHash": brow.get::<Option<String>, _>("tx_hash"),
            }),
            "",
        )
        .await?;

        tx.commit().await?;
        Ok(true)
    }

    /// Transitions a batch to `submission_unknown` on ambiguous relayer timeout/5xx/network drop.
    /// Keeps `payments.sweep_batch_id` LOCKED so funds are NEVER double-queued!
    pub async fn mark_batch_submission_unknown(
        &self,
        tenant_id: Uuid,
        batch_id: Uuid,
        reason: &str,
    ) -> Result<bool, sqlx::Error> {
        let mut tx = self.pool.begin().await?;
        let res = sqlx::query(
            "UPDATE sweep_batches
             SET status = 'submission_unknown', last_error = $3,
                 submission_attempted_at = COALESCE(submission_attempted_at, now()),
                 updated_at = now()
             WHERE id = $1 AND tenant_id = $2 AND status = 'queued'",
        )
        .bind(batch_id)
        .bind(tenant_id)
        .bind(reason)
        .execute(&mut *tx)
        .await?;
        if res.rows_affected() == 0 {
            tx.rollback().await?;
            return Ok(false);
        }
        Self::write_audit_tx(
            &mut tx,
            tenant_id,
            "sweep.submission_unknown",
            serde_json::json!({ "batchId": batch_id, "reason": reason }),
        )
        .await?;
        tx.commit().await?;
        Ok(true)
    }

    pub async fn list_batches_for_polling(
        &self,
        tenant_id: Uuid,
    ) -> Result<Vec<SweepBatchRecord>, sqlx::Error> {
        let rows = sqlx::query(
            "SELECT id, tenant_id, chain_id, status, factory_address, calldata, total_gross,
                    trigger_mode, tx_hash, item_count, confirmed_at, created_at
             FROM sweep_batches
             WHERE tenant_id = $1 AND status IN ('submitted', 'submission_unknown')
             ORDER BY created_at ASC LIMIT 100",
        )
        .bind(tenant_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|r| SweepBatchRecord {
                id: r.get("id"),
                tenant_id: r.get("tenant_id"),
                chain_id: r.get("chain_id"),
                status: r.get("status"),
                factory_address: r.get("factory_address"),
                calldata: r.get("calldata"),
                total_gross: r.get("total_gross"),
                trigger_mode: r.get("trigger_mode"),
                tx_hash: r.get("tx_hash"),
                item_count: r.get("item_count"),
                confirmed_at: r.get("confirmed_at"),
                created_at: r.get("created_at"),
            })
            .collect())
    }

    pub async fn sweep_batch_exists_for_tenant(
        &self,
        tenant_id: Uuid,
        batch_id: Uuid,
    ) -> Result<bool, sqlx::Error> {
        let row = sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(SELECT 1 FROM sweep_batches WHERE id = $1 AND tenant_id = $2)",
        )
        .bind(batch_id)
        .bind(tenant_id)
        .fetch_one(&self.pool)
        .await?;
        Ok(row)
    }

    /// Records a submission attempt before broadcast. Returns true only
    /// for the FIRST attempt: a queued batch that already has
    /// `submission_attempted_at` survived a crash/restart mid-submission,
    /// so a later rejection cannot prove the first attempt never
    /// broadcast and must not unlock payments.
    pub async fn record_batch_submission_attempt(
        &self,
        tenant_id: Uuid,
        batch_id: Uuid,
        idempotency_key: &str,
    ) -> Result<bool, sqlx::Error> {
        let mut tx = self.pool.begin().await?;
        let first = sqlx::query(
            "UPDATE sweep_batches
             SET idempotency_key = COALESCE(idempotency_key, $3),
                 submission_attempted_at = now(),
                 updated_at = now()
             WHERE id = $1 AND tenant_id = $2 AND status = 'queued'
               AND submission_attempted_at IS NULL
               AND (idempotency_key IS NULL OR idempotency_key = $3)",
        )
        .bind(batch_id)
        .bind(tenant_id)
        .bind(idempotency_key)
        .execute(&mut *tx)
        .await?;
        if first.rows_affected() > 0 {
            Self::write_audit_tx(
                &mut tx,
                tenant_id,
                "sweep.submission_attempted",
                serde_json::json!({ "batchId": batch_id, "idempotencyKey": idempotency_key }),
            )
            .await?;
            tx.commit().await?;
            return Ok(true);
        }
        let previous_attempt = sqlx::query(
            "SELECT status = 'queued' AND submission_attempted_at IS NOT NULL AS attempted,
                    idempotency_key = $3 AS key_matches
             FROM sweep_batches WHERE id = $1 AND tenant_id = $2",
        )
        .bind(batch_id)
        .bind(tenant_id)
        .bind(idempotency_key)
        .fetch_optional(&mut *tx)
        .await?;
        let Some(previous_attempt) = previous_attempt else {
            tx.rollback().await?;
            return Err(sqlx::Error::RowNotFound);
        };
        let attempted: bool = previous_attempt.get("attempted");
        let key_matches: bool = previous_attempt.get("key_matches");
        if attempted && key_matches {
            tx.commit().await?;
            Ok(false)
        } else if attempted {
            tx.rollback().await?;
            Err(sqlx::Error::Protocol(
                "sweep batch idempotency key does not match recorded key".to_string(),
            ))
        } else {
            tx.rollback().await?;
            Err(sqlx::Error::RowNotFound)
        }
    }

    pub async fn list_queued_batches_for_submission(
        &self,
        tenant_id: Uuid,
    ) -> Result<Vec<SweepBatchRecord>, sqlx::Error> {
        let rows = sqlx::query(
            "SELECT id, tenant_id, chain_id, status, factory_address, calldata, total_gross,
                    trigger_mode, tx_hash, item_count, confirmed_at, created_at
             FROM sweep_batches
             WHERE tenant_id = $1 AND status = 'queued' AND calldata IS NOT NULL AND factory_address IS NOT NULL
             ORDER BY created_at ASC LIMIT 25",
        )
        .bind(tenant_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|r| SweepBatchRecord {
                id: r.get("id"),
                tenant_id: r.get("tenant_id"),
                chain_id: r.get("chain_id"),
                status: r.get("status"),
                factory_address: r.get("factory_address"),
                calldata: r.get("calldata"),
                total_gross: r.get("total_gross"),
                trigger_mode: r.get("trigger_mode"),
                tx_hash: r.get("tx_hash"),
                item_count: r.get("item_count"),
                confirmed_at: r.get("confirmed_at"),
                created_at: r.get("created_at"),
            })
            .collect())
    }

    /// Marks a failed batch and unlocks its payments so they are NEVER permanently trapped.
    /// Manual requeue after broadcast (`submitted`/`submission_unknown`) is blocked unless
    /// `verified_reverted` is true (on-chain receipt returned status `0x0`).
    pub async fn requeue_failed_batch(
        &self,
        tenant_id: Uuid,
        batch_id: Uuid,
        reason: Option<&str>,
    ) -> Result<bool, sqlx::Error> {
        self.requeue_failed_batch_inner(tenant_id, batch_id, reason, false)
            .await
    }

    pub async fn requeue_reverted_batch(
        &self,
        tenant_id: Uuid,
        batch_id: Uuid,
        reason: &str,
    ) -> Result<bool, sqlx::Error> {
        self.requeue_failed_batch_inner(tenant_id, batch_id, Some(reason), true)
            .await
    }

    async fn requeue_failed_batch_inner(
        &self,
        tenant_id: Uuid,
        batch_id: Uuid,
        reason: Option<&str>,
        allow_submitted_revert: bool,
    ) -> Result<bool, sqlx::Error> {
        let mut tx = self.pool.begin().await?;
        let res = if allow_submitted_revert {
            sqlx::query(
                "UPDATE sweep_batches SET status = 'failed', last_error = $3, updated_at = now()
                 WHERE id = $1 AND tenant_id = $2 AND status IN ('queued', 'submitted')",
            )
        } else {
            sqlx::query(
                "UPDATE sweep_batches SET status = 'failed', last_error = $3, updated_at = now()
                 WHERE id = $1 AND tenant_id = $2 AND status = 'queued'",
            )
        }
        .bind(batch_id)
        .bind(tenant_id)
        .bind(reason)
        .execute(&mut *tx)
        .await?;
        if res.rows_affected() == 0 {
            tx.rollback().await?;
            return Ok(false);
        }
        sqlx::query("UPDATE payments SET sweep_batch_id = NULL, updated_at = now() WHERE sweep_batch_id = $1")
            .bind(batch_id)
            .execute(&mut *tx)
            .await?;
        sqlx::query("UPDATE sweep_items SET status = 'failed' WHERE batch_id = $1")
            .bind(batch_id)
            .execute(&mut *tx)
            .await?;
        Self::write_audit_tx(
            &mut tx,
            tenant_id,
            "sweep.failed",
            serde_json::json!({ "batchId": batch_id, "reason": reason }),
        )
        .await?;
        Self::enqueue_sweep_webhooks(
            &mut tx,
            batch_id,
            "sweep.failed",
            serde_json::json!({ "event": "sweep.failed", "batchId": batch_id, "reason": reason }),
            "",
        )
        .await?;
        tx.commit().await?;
        Ok(true)
    }

    // -------------------------------------------------------------------------
    // Leased Webhook Claiming / Result / Dead-Letter Retry (P0-5)
    // -------------------------------------------------------------------------

    pub async fn claim_due_webhooks(&self, limit: i64) -> Result<Vec<WebhookJob>, sqlx::Error> {
        let rows = sqlx::query(CLAIM_DUE_WEBHOOKS_SQL)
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
                lease_token: r.get("lease_token"),
                webhook_url: r.get("webhook_url"),
                webhook_secret_ref: r.get("webhook_secret_ref"),
            })
            .collect())
    }

    /// Records the outcome of one leased attempt. Returns `false` when the
    /// lease was lost (expired and reclaimed, or already resolved), in which
    /// case nothing is overwritten. `prior_attempts` is the count read at
    /// claim time and is only used to classify/back off; the stored count is
    /// incremented atomically in SQL.
    pub async fn mark_webhook_result(
        &self,
        id: Uuid,
        lease_token: Uuid,
        prior_attempts: i32,
        http_status: Option<i32>,
        permanent: bool,
        error_msg: Option<&str>,
    ) -> Result<bool, sqlx::Error> {
        use sweeproute_core::webhook::{
            classify_delivery_outcome, next_retry_delay_secs, DeliveryOutcome,
        };
        let outcome = classify_delivery_outcome(prior_attempts, http_status, permanent);
        let (status, delay_secs) = match outcome {
            DeliveryOutcome::Delivered => ("delivered", 0),
            DeliveryOutcome::DeadLetter => ("failed", 0),
            DeliveryOutcome::Retry => ("pending", next_retry_delay_secs(prior_attempts + 1)),
        };
        let last_error = if outcome == DeliveryOutcome::Delivered {
            None
        } else {
            error_msg
        };
        let res = sqlx::query(MARK_WEBHOOK_RESULT_SQL)
            .bind(id)
            .bind(lease_token)
            .bind(status)
            .bind(http_status)
            .bind(last_error)
            .bind(delay_secs.to_string())
            .execute(&self.pool)
            .await?;
        Ok(res.rows_affected() > 0)
    }

    pub async fn list_webhook_deliveries(
        &self,
        tenant_id: Uuid,
        limit: i64,
    ) -> Result<Vec<WebhookDeliveryRecord>, sqlx::Error> {
        let rows = sqlx::query(
            "SELECT w.id, w.project_id, w.event_type, w.attempts, w.status,
                    w.last_http_status, w.last_error, w.next_retry_at, w.delivered_at,
                    w.dead_lettered_at, w.lease_expires_at, w.created_at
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
                dead_lettered_at: r.get("dead_lettered_at"),
                lease_expires_at: r.get("lease_expires_at"),
                created_at: r.get("created_at"),
            })
            .collect())
    }

    pub async fn retry_webhook(
        &self,
        tenant_id: Uuid,
        webhook_id: Uuid,
    ) -> Result<RetryWebhookOutcome, sqlx::Error> {
        let res = sqlx::query(RETRY_WEBHOOK_SQL)
            .bind(webhook_id)
            .bind(tenant_id)
            .execute(&self.pool)
            .await?;
        if res.rows_affected() > 0 {
            return Ok(RetryWebhookOutcome::Requeued);
        }
        let exists = sqlx::query(
            "SELECT w.id FROM webhook_deliveries w
             JOIN projects p ON p.id = w.project_id
             WHERE w.id = $1 AND p.tenant_id = $2",
        )
        .bind(webhook_id)
        .bind(tenant_id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(if exists.is_some() {
            RetryWebhookOutcome::NotRetryable
        } else {
            RetryWebhookOutcome::NotFound
        })
    }

    /// Sets/clears a project's webhook URL and/or replaces its secret
    /// reference, tenant-scoped. The secret value lives only in the file
    /// provider (C13); the database stores ref + fingerprint and any legacy
    /// sealed copy is wiped. `webhook_url: None` leaves the URL unchanged;
    /// `Some(None)` clears it. Returns `None` for an unknown/cross-tenant project.
    #[allow(clippy::option_option)] // absent vs null vs value
    pub async fn update_project_webhook(
        &self,
        tenant_id: Uuid,
        project_id: Uuid,
        webhook_url: Option<Option<&str>>,
        secret_ref: Option<(&str, &str)>,
    ) -> Result<Option<ProjectRecord>, sqlx::Error> {
        let (reference, fingerprint) = match secret_ref {
            Some((r, f)) => (Some(r), Some(f)),
            None => (None, None),
        };
        let row = sqlx::query(
            "UPDATE projects SET
                webhook_url = CASE WHEN $3 THEN $4 ELSE webhook_url END,
                webhook_secret_ref = COALESCE($5, webhook_secret_ref),
                webhook_secret_fingerprint = COALESCE($6, webhook_secret_fingerprint),
                webhook_secret = NULL
             WHERE id = $1 AND tenant_id = $2
             RETURNING id, tenant_id, name, recipient_address, fee_payer_mode,
                       webhook_url, operator_fee_bps, created_at",
        )
        .bind(project_id)
        .bind(tenant_id)
        .bind(webhook_url.is_some())
        .bind(webhook_url.flatten())
        .bind(reference)
        .bind(fingerprint)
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
}

#[cfg(test)]
mod tests;
