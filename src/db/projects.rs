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
        .fetch_one(&self.pool)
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
}
