//! Merchant account, user, TOTP-secret and refresh-session queries
//! (split from `db.rs` for SR-QUAL-04; behaviour unchanged, stored
//! tenant/user names frozen).

use super::records::{
    execute_affected, execute_ignore, execute_ok, fetch_all_mapped, fetch_one_get,
    fetch_optional_mapped, row_get,
};
use super::{
    Duration, NodeDb, OffsetDateTime, PasswordResetClaim, RefreshRotate, RefreshSession, Row,
    TenantRecord, UserRow, UserSummary, Uuid, PROMOTE_TOTP_PENDING_SQL,
};

fn user_row(r: &sqlx::postgres::PgRow) -> UserRow {
    row_get!(r => UserRow {
        id,
        tenant_id,
        email,
        password_hash,
        role,
        totp_secret_ref,
        totp_secret_fingerprint,
        totp_pending_secret_ref,
        totp_pending_secret_fingerprint,
        totp_pending_expires_at,
        totp_enabled,
        last_totp_step,
    })
}

impl NodeDb {
    pub async fn list_tenant_ids(&self) -> Result<Vec<Uuid>, sqlx::Error> {
        fetch_all_mapped(
            &self.pool,
            sqlx::query("SELECT id FROM tenants ORDER BY created_at ASC"),
            |r| r.get("id"),
        )
        .await
    }

    pub async fn has_root_user(&self) -> Result<bool, sqlx::Error> {
        fetch_one_get(
            &self.pool,
            sqlx::query("SELECT EXISTS(SELECT 1 FROM users WHERE role = 'root') AS present"),
            "present",
        )
        .await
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

        execute_ok(
            &mut *tx,
            sqlx::query(
                "INSERT INTO tenants (id, name, mode, operator_collector) VALUES ($1,$2,$3,$4)",
            )
            .bind(tenant_id)
            .bind(tenant_name)
            .bind(mode)
            .bind(operator_collector),
        )
        .await?;

        execute_ok(
            &mut *tx,
            sqlx::query("INSERT INTO users (id, tenant_id, email, password_hash, role) VALUES ($1,$2,$3,$4,'root')")
                .bind(user_id)
                .bind(tenant_id)
                .bind(email)
                .bind(password_hash),
        )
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
                totp_secret_fingerprint: None,
                totp_pending_secret_ref: None,
                totp_pending_secret_fingerprint: None,
                totp_pending_expires_at: None,
                totp_enabled: false,
                last_totp_step: 0,
            },
        ))
    }

    pub(crate) async fn create_tenant_tx(
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        name: &str,
        mode: &str,
        operator_collector: &str,
    ) -> Result<TenantRecord, sqlx::Error> {
        let tenant_id = Uuid::new_v4();
        execute_ok(
            &mut **tx,
            sqlx::query(
                "INSERT INTO tenants (id, name, mode, operator_collector) VALUES ($1,$2,$3,$4)",
            )
            .bind(tenant_id)
            .bind(name)
            .bind(mode)
            .bind(operator_collector),
        )
        .await?;
        Ok(TenantRecord {
            id: tenant_id,
            name: name.to_string(),
            mode: mode.to_string(),
            operator_collector: operator_collector.to_string(),
        })
    }

    pub(crate) async fn create_user_tx(
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        tenant_id: Uuid,
        email: &str,
        password_hash: &str,
        role: &str,
    ) -> Result<Uuid, sqlx::Error> {
        let id = Uuid::new_v4();
        execute_ok(
            &mut **tx,
            sqlx::query(
                "INSERT INTO users (id, tenant_id, email, password_hash, role) VALUES ($1,$2,$3,$4,$5)",
            )
            .bind(id)
            .bind(tenant_id)
            .bind(email)
            .bind(password_hash)
            .bind(role),
        )
        .await?;
        Ok(id)
    }

    pub async fn create_user(
        &self,
        tenant_id: Uuid,
        email: &str,
        password_hash: &str,
        role: &str,
    ) -> Result<Uuid, sqlx::Error> {
        let id = Uuid::new_v4();
        execute_ok(
            &self.pool,
            sqlx::query(
                "INSERT INTO users (id, tenant_id, email, password_hash, role) VALUES ($1,$2,$3,$4,$5)",
            )
            .bind(id)
            .bind(tenant_id)
            .bind(email)
            .bind(password_hash)
            .bind(role),
        )
        .await?;
        Ok(id)
    }

    /// Tenant user list for the operator screen. No hashes, no secrets.
    pub async fn list_users(&self, tenant_id: Uuid) -> Result<Vec<UserSummary>, sqlx::Error> {
        fetch_all_mapped(
            &self.pool,
            sqlx::query(
                "SELECT id, email, role, totp_enabled FROM users
             WHERE tenant_id = $1 ORDER BY created_at ASC",
            )
            .bind(tenant_id),
            |r| {
                row_get!(r => UserSummary {
                    id,
                    email,
                    role,
                    totp_enabled,
                })
            },
        )
        .await
    }

    pub async fn count_root_users(&self, tenant_id: Uuid) -> Result<i64, sqlx::Error> {
        fetch_one_get(
            &self.pool,
            sqlx::query("SELECT COUNT(*) AS cnt FROM users WHERE tenant_id = $1 AND role = 'root'")
                .bind(tenant_id),
            "cnt",
        )
        .await
    }

    pub async fn update_user_role(
        &self,
        tenant_id: Uuid,
        user_id: Uuid,
        role: &str,
    ) -> Result<bool, sqlx::Error> {
        execute_affected(
            &self.pool,
            sqlx::query("UPDATE users SET role = $3 WHERE tenant_id = $1 AND id = $2")
                .bind(tenant_id)
                .bind(user_id)
                .bind(role),
        )
        .await
    }

    pub async fn update_user_password(
        &self,
        user_id: Uuid,
        password_hash: &str,
    ) -> Result<bool, sqlx::Error> {
        execute_affected(
            &self.pool,
            sqlx::query("UPDATE users SET password_hash = $2 WHERE id = $1")
                .bind(user_id)
                .bind(password_hash),
        )
        .await
    }

    /// Password change ends every session: all refresh families for the
    /// user are revoked, which also kills issued access tokens.
    pub async fn revoke_all_refresh_families(&self, user_id: Uuid, reason: &str) {
        execute_ignore(
            &self.pool,
            sqlx::query(
                "UPDATE refresh_token_families SET revoked_at = now(), revoke_reason = $2
             WHERE user_id = $1 AND revoked_at IS NULL",
            )
            .bind(user_id)
            .bind(reason),
        )
        .await;
    }

    pub async fn find_user_by_email(&self, email: &str) -> Result<Option<UserRow>, sqlx::Error> {
        fetch_optional_mapped(
            &self.pool,
            sqlx::query(
                "SELECT id, tenant_id, email, password_hash, role, totp_secret_ref, totp_secret_fingerprint,
                    totp_pending_secret_ref, totp_pending_secret_fingerprint,
                    totp_pending_expires_at, totp_enabled, last_totp_step
             FROM users WHERE lower(email) = lower($1)",
            )
            .bind(email),
            user_row,
        )
        .await
    }

    /// The tenant a user belongs to, by user id alone. The
    /// operator-initiated reset (N-A1) uses it only to tell a
    /// cross-tenant target (refused and audit-logged) apart from an
    /// unknown user; tenant-scoped reads keep using `list_users`.
    pub async fn find_user_tenant_id(&self, user_id: Uuid) -> Result<Option<Uuid>, sqlx::Error> {
        fetch_optional_mapped(
            &self.pool,
            sqlx::query("SELECT tenant_id FROM users WHERE id = $1").bind(user_id),
            |r| r.get("tenant_id"),
        )
        .await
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
        execute_ok(
            &self.pool,
            sqlx::query(
                "UPDATE users SET totp_secret_ref = $2, totp_secret_fingerprint = $3,
                              totp_enabled = $4,
                              totp_pending_secret_ref = NULL,
                              totp_pending_secret_fingerprint = NULL,
                              totp_pending_expires_at = NULL
             WHERE id = $1",
            )
            .bind(user_id)
            .bind(secret_ref)
            .bind(fingerprint)
            .bind(enabled),
        )
        .await
    }

    /// Stages a pending TOTP replacement: reference + fingerprint + expiry
    /// only (C13); the active secret stays enabled and valid until promotion.
    pub async fn stage_totp_pending_secret_ref(
        &self,
        user_id: Uuid,
        reference: &str,
        fingerprint: &str,
    ) -> Result<(), sqlx::Error> {
        execute_ok(
            &self.pool,
            sqlx::query(
                "UPDATE users SET totp_pending_secret_ref = $2,
                              totp_pending_secret_fingerprint = $3,
                              totp_pending_expires_at = now() + interval '10 minutes'
             WHERE id = $1",
            )
            .bind(user_id)
            .bind(reference)
            .bind(fingerprint),
        )
        .await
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
        execute_affected(
            &self.pool,
            sqlx::query(PROMOTE_TOTP_PENDING_SQL)
                .bind(user_id)
                .bind(expected_pending_ref)
                .bind(step),
        )
        .await
    }

    /// Atomically claims a TOTP step. Returns false when the step was
    /// already claimed (concurrent replay): exactly one caller wins.
    /// Callers must reject on false, not ignore it.
    pub async fn update_last_totp_step(
        &self,
        user_id: Uuid,
        step: i64,
    ) -> Result<bool, sqlx::Error> {
        execute_affected(
            &self.pool,
            sqlx::query(
                "UPDATE users SET last_totp_step = $2 WHERE id = $1 AND last_totp_step < $2",
            )
            .bind(user_id)
            .bind(step),
        )
        .await
    }

    pub async fn get_tenant(&self, tenant_id: Uuid) -> Result<Option<TenantRecord>, sqlx::Error> {
        fetch_optional_mapped(
            &self.pool,
            sqlx::query("SELECT id, name, mode, operator_collector FROM tenants WHERE id = $1")
                .bind(tenant_id),
            |r| {
                row_get!(r => TenantRecord {
                    id,
                    name,
                    mode,
                    operator_collector,
                })
            },
        )
        .await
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
        execute_ok(
            &mut *tx,
            sqlx::query(
                "INSERT INTO refresh_token_families (id, tenant_id, user_id, expires_at)
             VALUES ($1,$2,$3,$4)",
            )
            .bind(family_id)
            .bind(tenant_id)
            .bind(user_id)
            .bind(expires_at),
        )
        .await?;
        execute_ok(
            &mut *tx,
            sqlx::query(
                "INSERT INTO refresh_tokens (id, family_id, token_hash, expires_at)
             VALUES ($1,$2,$3,$4)",
            )
            .bind(Uuid::new_v4())
            .bind(family_id)
            .bind(token_hash)
            .bind(expires_at),
        )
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
            execute_ok(
                &mut *tx,
                sqlx::query(
                    "UPDATE refresh_token_families
                 SET revoked_at = now(), revoke_reason = 'refresh_replay'
                 WHERE id = $1 AND revoked_at IS NULL",
                )
                .bind(family_id),
            )
            .await?;
            execute_ok(
                &mut *tx,
                sqlx::query(
                    "INSERT INTO audit_logs (tenant_id, user_id, action, details)
                 VALUES ($1,$2,'auth.refresh_replay_revoked',$3)",
                )
                .bind(tenant_id)
                .bind(user_id)
                .bind(serde_json::json!({ "familyId": family_id })),
            )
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
        execute_ok(
            &mut *tx,
            sqlx::query("UPDATE refresh_tokens SET used_at = now() WHERE id = $1")
                .bind(row.get::<Uuid, _>("token_id")),
        )
        .await?;
        execute_ok(
            &mut *tx,
            sqlx::query(
                "INSERT INTO refresh_tokens (id, family_id, token_hash, expires_at)
             VALUES ($1,$2,$3,$4)",
            )
            .bind(Uuid::new_v4())
            .bind(family_id)
            .bind(new_token_hash)
            .bind(family_expires_at),
        )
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
        execute_ignore(
            &self.pool,
            sqlx::query(
                "UPDATE refresh_token_families SET revoked_at = now(), revoke_reason = $2
             WHERE id = $1 AND revoked_at IS NULL",
            )
            .bind(family_id)
            .bind(reason),
        )
        .await;
    }

    pub async fn revoke_refresh_family_by_token(&self, token_hash: &str, reason: &str) {
        execute_ignore(
            &self.pool,
            sqlx::query(
                "UPDATE refresh_token_families SET revoked_at = now(), revoke_reason = $2
             WHERE revoked_at IS NULL
               AND id = (SELECT family_id FROM refresh_tokens WHERE token_hash = $1)",
            )
            .bind(token_hash)
            .bind(reason),
        )
        .await;
    }

    // ---- Password reset tokens (story U1, migration 0033) ----

    /// Issues a reset token for a user: every earlier unused token
    /// for the user is marked used in the same transaction, so only
    /// the newest reset link can ever complete. Only the token's
    /// SHA-256 hash is stored; the raw token exists only in the
    /// caller's hands and in the reset email it queues.
    pub async fn create_password_reset_token(
        &self,
        tenant_id: Uuid,
        user_id: Uuid,
        token_hash: &str,
        ttl_minutes: i64,
    ) -> Result<(), sqlx::Error> {
        let mut tx = self.pool.begin().await?;
        Self::create_password_reset_token_tx(&mut tx, tenant_id, user_id, token_hash, ttl_minutes)
            .await?;
        tx.commit().await?;
        Ok(())
    }

    pub(crate) async fn create_password_reset_token_tx(
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        tenant_id: Uuid,
        user_id: Uuid,
        token_hash: &str,
        ttl_minutes: i64,
    ) -> Result<(), sqlx::Error> {
        execute_ok(
            &mut **tx,
            sqlx::query(
                "UPDATE password_reset_tokens SET used_at = now()
             WHERE user_id = $1 AND used_at IS NULL",
            )
            .bind(user_id),
        )
        .await?;
        execute_ok(
            &mut **tx,
            sqlx::query(
                "INSERT INTO password_reset_tokens (id, tenant_id, user_id, token_hash, expires_at)
             VALUES ($1,$2,$3,$4, now() + make_interval(mins => $5::int))",
            )
            .bind(Uuid::new_v4())
            .bind(tenant_id)
            .bind(user_id)
            .bind(token_hash)
            .bind(ttl_minutes),
        )
        .await?;
        Ok(())
    }

    /// Atomically claims a reset token by hash: the row is marked
    /// used only while it is unused and unexpired, so a replayed,
    /// raced or expired token claims nothing and returns None.
    pub async fn claim_password_reset_token(
        &self,
        token_hash: &str,
    ) -> Result<Option<PasswordResetClaim>, sqlx::Error> {
        fetch_optional_mapped(
            &self.pool,
            sqlx::query(
                "UPDATE password_reset_tokens t SET used_at = now()
             FROM users u
             WHERE t.token_hash = $1 AND t.used_at IS NULL AND t.expires_at > now()
               AND u.id = t.user_id
             RETURNING t.tenant_id AS tenant_id, t.user_id AS user_id, u.email AS email",
            )
            .bind(token_hash),
            |r| {
                row_get!(r => PasswordResetClaim {
                    tenant_id,
                    user_id,
                    email,
                })
            },
        )
        .await
    }

    /// Returns `true` when `tenant_id` has mode `operator` or `hybrid`
    /// (DESIGN §2 D3: operator-mode tenant-scoped roles resolve to node scope).
    pub async fn is_node_scope_tenant(&self, tenant_id: Uuid) -> Result<bool, sqlx::Error> {
        let mode: Option<String> = sqlx::query_scalar("SELECT mode FROM tenants WHERE id = $1")
            .bind(tenant_id)
            .fetch_optional(&self.pool)
            .await?;
        Ok(matches!(mode.as_deref(), Some("operator" | "hybrid")))
    }
}
