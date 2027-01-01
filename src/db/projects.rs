//! Project (merchant) queries: create, lookup, list, disable/enable
//! and API-key rotation (split from `db.rs` for the quality-gate
//! line cap; behaviour, SQL and wire shapes unchanged). Row-to-
//! record mapping lives once in `project_record` below.

use super::{NodeDb, ProjectRecord, Row, Uuid};

pub(super) fn project_record(r: &sqlx::postgres::PgRow) -> ProjectRecord {
    ProjectRecord {
        id: r.get("id"),
        tenant_id: r.get("tenant_id"),
        name: r.get("name"),
        recipient_address: r.get("recipient_address"),
        fee_payer_mode: r.get("fee_payer_mode"),
        webhook_url: r.get("webhook_url"),
        operator_fee_bps: r.get("operator_fee_bps"),
        created_at: r.get("created_at"),
        disabled_at: r.get("disabled_at"),
    }
}

impl NodeDb {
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
        let mut tx = self.pool.begin().await?;
        let proj = Self::create_project_tx(
            &mut tx,
            tenant_id,
            name,
            recipient_address,
            fee_payer_mode,
            webhook_url,
            webhook_secret_ref,
            webhook_secret_fingerprint,
            api_key_hash,
            operator_fee_bps,
        )
        .await?;
        tx.commit().await?;
        Ok(proj)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn create_project_tx(
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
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
                       webhook_url, operator_fee_bps, created_at, disabled_at",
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
        .fetch_one(&mut **tx)
        .await?;

        Ok(project_record(&row))
    }

    pub async fn find_project_by_api_key_hash(
        &self,
        key_hash: &str,
    ) -> Result<Option<ProjectRecord>, sqlx::Error> {
        let row = sqlx::query(
            "SELECT id, tenant_id, name, recipient_address, fee_payer_mode,
                    webhook_url, operator_fee_bps, created_at, disabled_at
             FROM projects WHERE api_key_hash = $1",
        )
        .bind(key_hash)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.as_ref().map(project_record))
    }

    pub async fn list_projects(&self, tenant_id: Uuid) -> Result<Vec<ProjectRecord>, sqlx::Error> {
        let rows = sqlx::query(
            "SELECT id, tenant_id, name, recipient_address, fee_payer_mode,
                    webhook_url, operator_fee_bps, created_at, disabled_at
             FROM projects WHERE tenant_id = $1 ORDER BY created_at DESC",
        )
        .bind(tenant_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().map(|r| project_record(&r)).collect())
    }

    pub async fn list_projects_for_scope(
        &self,
        tenant_id: Uuid,
        include_node_scope: bool,
    ) -> Result<Vec<ProjectRecord>, sqlx::Error> {
        if include_node_scope && self.is_node_scope_tenant(tenant_id).await? {
            self.list_projects_in_node(tenant_id).await
        } else {
            self.list_projects(tenant_id).await
        }
    }

    pub async fn list_projects_in_node(
        &self,
        operator_tenant_id: Uuid,
    ) -> Result<Vec<ProjectRecord>, sqlx::Error> {
        let rows = sqlx::query(
            "SELECT pr.id, pr.tenant_id, pr.name, pr.recipient_address, pr.fee_payer_mode,
                    pr.webhook_url, pr.operator_fee_bps, pr.created_at, pr.disabled_at
             FROM projects pr
             JOIN tenants t ON t.id = pr.tenant_id
             WHERE t.id = $1 OR t.mode = 'merchant'
             ORDER BY pr.created_at DESC",
        )
        .bind(operator_tenant_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().map(|r| project_record(&r)).collect())
    }

    pub async fn get_project_in_node(
        &self,
        operator_tenant_id: Uuid,
        project_id: Uuid,
    ) -> Result<Option<ProjectRecord>, sqlx::Error> {
        let row = sqlx::query(
            "SELECT pr.id, pr.tenant_id, pr.name, pr.recipient_address, pr.fee_payer_mode,
                    pr.webhook_url, pr.operator_fee_bps, pr.created_at, pr.disabled_at
             FROM projects pr
             JOIN tenants t ON t.id = pr.tenant_id
             WHERE pr.id = $1 AND (t.id = $2 OR t.mode = 'merchant')",
        )
        .bind(project_id)
        .bind(operator_tenant_id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.as_ref().map(project_record))
    }

    pub async fn get_project(
        &self,
        tenant_id: Uuid,
        project_id: Uuid,
    ) -> Result<Option<ProjectRecord>, sqlx::Error> {
        let row = sqlx::query(
            "SELECT id, tenant_id, name, recipient_address, fee_payer_mode,
                    webhook_url, operator_fee_bps, created_at, disabled_at
             FROM projects WHERE id = $1 AND tenant_id = $2",
        )
        .bind(project_id)
        .bind(tenant_id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.as_ref().map(project_record))
    }

    /// Safe merchant removal: disable or re-enable a project. Rows are
    /// never deleted, so unpaid invoices keep their record and old paid
    /// deposits still sweep. Returns the project plus open and paid
    /// deposit counts so the operator sees what is still in flight.
    pub async fn set_project_disabled(
        &self,
        tenant_id: Uuid,
        project_id: Uuid,
        disabled: bool,
    ) -> Result<Option<(ProjectRecord, i64, i64)>, sqlx::Error> {
        let row = sqlx::query(
            "UPDATE projects SET disabled_at = CASE WHEN $3 THEN COALESCE(disabled_at, now()) ELSE NULL END
             WHERE id = $1 AND tenant_id = $2
             RETURNING id, tenant_id, name, recipient_address, fee_payer_mode,
                       webhook_url, operator_fee_bps, created_at, disabled_at",
        )
        .bind(project_id)
        .bind(tenant_id)
        .bind(disabled)
        .fetch_optional(&self.pool)
        .await?;
        let Some(row) = row else { return Ok(None) };
        let counts = sqlx::query(
            "SELECT count(*) FILTER (WHERE status IN ('pending','scanning','confirming')) AS open_count,
                    count(*) FILTER (WHERE received_amount <> '0') AS paid_count
             FROM payments WHERE project_id = $1",
        )
        .bind(project_id)
        .fetch_one(&self.pool)
        .await?;
        Ok(Some((
            project_record(&row),
            counts.get("open_count"),
            counts.get("paid_count"),
        )))
    }

    /// Rotate a project's merchant API key. Only the hash is stored;
    /// the old key stops working as soon as this update lands.
    pub async fn rotate_project_api_key(
        &self,
        tenant_id: Uuid,
        project_id: Uuid,
        api_key_hash: &str,
    ) -> Result<bool, sqlx::Error> {
        let result =
            sqlx::query("UPDATE projects SET api_key_hash = $3 WHERE id = $1 AND tenant_id = $2")
                .bind(project_id)
                .bind(tenant_id)
                .bind(api_key_hash)
                .execute(&self.pool)
                .await?;
        Ok(result.rows_affected() > 0)
    }

    pub async fn list_payments_in_node(
        &self,
        operator_tenant_id: Uuid,
        limit: i64,
    ) -> Result<Vec<super::PaymentRecord>, sqlx::Error> {
        let rows = sqlx::query(
            "SELECT p.id, p.project_id, p.chain_id, p.token_address, p.token_symbol, p.token_decimals,
                    d.deposit_address, d.order_id, p.base_amount, p.expected_amount, p.received_amount,
                    p.platform_fee, p.operator_fee, p.net_amount, p.fee_payer_mode, p.status, p.confirmations,
                    p.expires_at, p.created_at
             FROM payments p
             JOIN projects pr ON pr.id = p.project_id
             JOIN tenants t ON t.id = pr.tenant_id
             JOIN deposit_addresses d ON d.id = p.deposit_address_id
             WHERE t.id = $1 OR t.mode = 'merchant'
             ORDER BY p.created_at DESC LIMIT $2",
        )
        .bind(operator_tenant_id)
        .bind(limit.clamp(1, 200))
        .fetch_all(&self.pool)
        .await?;

        Ok(rows
            .into_iter()
            .map(|r| super::PaymentRecord {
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

    pub async fn list_payments_for_scope(
        &self,
        tenant_id: Uuid,
        include_node_scope: bool,
        limit: i64,
    ) -> Result<Vec<super::PaymentRecord>, sqlx::Error> {
        if include_node_scope && self.is_node_scope_tenant(tenant_id).await? {
            self.list_payments_in_node(tenant_id, limit).await
        } else {
            self.list_payments(tenant_id, limit).await
        }
    }
}
