//! Casbin `casbin_rule` SQL operations and RBAC audit log queries on `NodeDb`.
//!
//! All Casbin `Adapter` trait logic lives in `crate::rbac::adapter`; this
//! module holds only the `sqlx` queries so database access stays centralized
//! under `src/db/`.

use serde::Serialize;
use sqlx::postgres::PgRow;
use sqlx::{Postgres, QueryBuilder, Row};
use time::OffsetDateTime;
use uuid::Uuid;

use super::NodeDb;

const INSERT_CASBIN_RULE_SQL: &str = "INSERT INTO casbin_rule (ptype, v0, v1, v2, v3, v4, v5)
     VALUES ($1, $2, $3, $4, $5, $6, $7)
     ON CONFLICT (ptype, v0, v1, v2, v3, v4, v5) DO NOTHING";

const DELETE_CASBIN_RULE_SQL: &str = "DELETE FROM casbin_rule
     WHERE ptype = $1
       AND v0 = $2 AND v1 = $3 AND v2 = $4
       AND v3 = $5 AND v4 = $6 AND v5 = $7";

#[derive(Debug, Clone)]
pub(crate) struct CasbinRuleRow {
    pub ptype: String,
    pub v0: String,
    pub v1: String,
    pub v2: String,
    pub v3: String,
    pub v4: String,
    pub v5: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RbacAuditRecord {
    pub id: i64,
    pub user_id: Option<Uuid>,
    pub action: String,
    pub details: serde_json::Value,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

fn row_to_casbin_rule(r: PgRow) -> CasbinRuleRow {
    CasbinRuleRow {
        ptype: r.get("ptype"),
        v0: r.get("v0"),
        v1: r.get("v1"),
        v2: r.get("v2"),
        v3: r.get("v3"),
        v4: r.get("v4"),
        v5: r.get("v5"),
    }
}

async fn exec_rule_stmt<'e, E>(
    executor: E,
    sql: &str,
    row: &CasbinRuleRow,
) -> Result<u64, sqlx::Error>
where
    E: sqlx::Executor<'e, Database = Postgres>,
{
    let res = sqlx::query(sql)
        .bind(&row.ptype)
        .bind(&row.v0)
        .bind(&row.v1)
        .bind(&row.v2)
        .bind(&row.v3)
        .bind(&row.v4)
        .bind(&row.v5)
        .execute(executor)
        .await?;
    Ok(res.rows_affected())
}

impl NodeDb {
    /// Returns `true` when `tenant_id` is initialized: `rbac_policy_state` is
    /// authoritative when a row exists; when no state row exists (e.g. tenants
    /// seeded between 0035 and the 0036 state-retention fix), falls back to
    /// checking whether any `casbin_rule` `p` rows exist for this tenant.
    pub(crate) async fn casbin_has_tenant_policies(
        &self,
        tenant_id: Uuid,
    ) -> Result<bool, sqlx::Error> {
        let state = sqlx::query_scalar::<_, bool>(
            "SELECT initialized FROM rbac_policy_state WHERE tenant_id = $1",
        )
        .bind(tenant_id)
        .fetch_optional(&self.pool)
        .await?;
        if let Some(initialized) = state {
            return Ok(initialized);
        }

        let tenant_dom = format!("tenant:{tenant_id}");
        let project_dom = format!("tenant:{tenant_id}:project:*");
        sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(
                SELECT 1 FROM casbin_rule
                WHERE ptype = 'p' AND (v1 = $1 OR v1 = $2)
            )",
        )
        .bind(tenant_dom)
        .bind(project_dom)
        .fetch_one(&self.pool)
        .await
    }

    /// Records `tenant_id` as initialized in `rbac_policy_state` so revoking
    /// every rule later does not cause the tenant to fall back to defaults.
    pub(crate) async fn casbin_mark_tenant_initialized(
        &self,
        tenant_id: Uuid,
    ) -> Result<(), sqlx::Error> {
        sqlx::query(
            "INSERT INTO rbac_policy_state (tenant_id, initialized, updated_at)
             VALUES ($1, TRUE, NOW())
             ON CONFLICT (tenant_id) DO UPDATE
             SET initialized = TRUE, updated_at = NOW()",
        )
        .bind(tenant_id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub(crate) async fn casbin_mark_tenant_initialized_tx(
        tx: &mut sqlx::Transaction<'_, Postgres>,
        tenant_id: Uuid,
    ) -> Result<(), sqlx::Error> {
        sqlx::query(
            "INSERT INTO rbac_policy_state (tenant_id, initialized, updated_at)
             VALUES ($1, TRUE, NOW())
             ON CONFLICT (tenant_id) DO UPDATE
             SET initialized = TRUE, updated_at = NOW()",
        )
        .bind(tenant_id)
        .execute(&mut **tx)
        .await?;
        Ok(())
    }

    pub(crate) async fn casbin_add_policies_tx(
        tx: &mut sqlx::Transaction<'_, Postgres>,
        rows: &[CasbinRuleRow],
    ) -> Result<bool, sqlx::Error> {
        let mut affected = 0u64;
        for row in rows {
            affected += exec_rule_stmt(&mut **tx, INSERT_CASBIN_RULE_SQL, row).await?;
        }
        Ok(affected > 0)
    }

    pub(crate) async fn casbin_load_all(&self) -> Result<Vec<CasbinRuleRow>, sqlx::Error> {
        let rows = sqlx::query(
            "SELECT ptype, v0, v1, v2, v3, v4, v5
             FROM casbin_rule
             ORDER BY id ASC",
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().map(row_to_casbin_rule).collect())
    }

    pub(crate) async fn casbin_load_filtered(
        &self,
        p_domains: &[String],
        g_domains: &[String],
    ) -> Result<Vec<CasbinRuleRow>, sqlx::Error> {
        let mut out = Vec::new();
        for (ptype_prefix, col, domains) in [("p%", "v1", p_domains), ("g%", "v2", g_domains)] {
            if domains.is_empty() {
                continue;
            }
            let sql = format!(
                "SELECT ptype, v0, v1, v2, v3, v4, v5
                 FROM casbin_rule
                 WHERE ptype LIKE $1 AND {col} = ANY($2)
                 ORDER BY id ASC"
            );
            let rows = sqlx::query(&sql)
                .bind(ptype_prefix)
                .bind(domains)
                .fetch_all(&self.pool)
                .await?;
            out.extend(rows.into_iter().map(row_to_casbin_rule));
        }
        Ok(out)
    }

    pub(crate) async fn casbin_save_all(&self, rows: &[CasbinRuleRow]) -> Result<(), sqlx::Error> {
        let mut tx = self.pool.begin().await?;
        sqlx::query("DELETE FROM casbin_rule")
            .execute(&mut *tx)
            .await?;
        for row in rows {
            exec_rule_stmt(&mut *tx, INSERT_CASBIN_RULE_SQL, row).await?;
        }
        tx.commit().await?;
        Ok(())
    }

    pub(crate) async fn casbin_clear_all(&self) -> Result<(), sqlx::Error> {
        sqlx::query("DELETE FROM casbin_rule")
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub(crate) async fn casbin_add_policy(&self, row: &CasbinRuleRow) -> Result<bool, sqlx::Error> {
        Ok(exec_rule_stmt(&self.pool, INSERT_CASBIN_RULE_SQL, row).await? > 0)
    }

    pub(crate) async fn casbin_add_policies(
        &self,
        rows: &[CasbinRuleRow],
    ) -> Result<bool, sqlx::Error> {
        self.casbin_exec_batch(INSERT_CASBIN_RULE_SQL, rows).await
    }

    pub(crate) async fn casbin_remove_policy(
        &self,
        row: &CasbinRuleRow,
    ) -> Result<bool, sqlx::Error> {
        Ok(exec_rule_stmt(&self.pool, DELETE_CASBIN_RULE_SQL, row).await? > 0)
    }

    pub(crate) async fn casbin_remove_policies(
        &self,
        rows: &[CasbinRuleRow],
    ) -> Result<bool, sqlx::Error> {
        self.casbin_exec_batch(DELETE_CASBIN_RULE_SQL, rows).await
    }

    async fn casbin_exec_batch(
        &self,
        sql: &str,
        rows: &[CasbinRuleRow],
    ) -> Result<bool, sqlx::Error> {
        if rows.is_empty() {
            return Ok(true);
        }
        let mut tx = self.pool.begin().await?;
        let mut affected = 0u64;
        for row in rows {
            affected += exec_rule_stmt(&mut *tx, sql, row).await?;
        }
        tx.commit().await?;
        Ok(affected > 0)
    }

    pub(crate) async fn casbin_remove_filtered_policy(
        &self,
        ptype: &str,
        field_index: usize,
        field_values: Vec<String>,
    ) -> Result<bool, sqlx::Error> {
        let mut qb: QueryBuilder<Postgres> =
            QueryBuilder::new("DELETE FROM casbin_rule WHERE ptype = ");
        qb.push_bind(ptype);
        for (offset, val) in field_values.into_iter().enumerate() {
            if val.is_empty() {
                continue;
            }
            let col_idx = field_index + offset;
            if col_idx >= 6 {
                break;
            }
            let col = match col_idx {
                0 => "v0",
                1 => "v1",
                2 => "v2",
                3 => "v3",
                4 => "v4",
                _ => "v5",
            };
            qb.push(" AND ").push(col).push(" = ").push_bind(val);
        }
        let res = qb.build().execute(&self.pool).await?;
        Ok(res.rows_affected() > 0)
    }

    /// Recent RBAC policy and assignment audit records for the tenant.
    pub async fn list_rbac_audit_logs(
        &self,
        tenant_id: Uuid,
        limit: i64,
    ) -> Result<Vec<RbacAuditRecord>, sqlx::Error> {
        let rows = sqlx::query(
            "SELECT id, user_id, action, details, created_at
             FROM audit_logs
             WHERE tenant_id = $1 AND action LIKE 'rbac.%'
             ORDER BY created_at DESC
             LIMIT $2",
        )
        .bind(tenant_id)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;

        Ok(rows
            .into_iter()
            .map(|r| RbacAuditRecord {
                id: r.get("id"),
                user_id: r.get("user_id"),
                action: r.get("action"),
                details: r.get("details"),
                created_at: r.get("created_at"),
            })
            .collect())
    }
}
