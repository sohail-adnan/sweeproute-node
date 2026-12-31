//! Per-tenant Casbin RBAC policy persistence and audit queries (story U4).

use serde::Serialize;
use sqlx::Row;
use time::OffsetDateTime;
use uuid::Uuid;

use super::NodeDb;

#[derive(Debug, Clone)]
pub struct RbacRuleRow {
    pub scope: String,
    pub role: String,
    pub resource: String,
    pub action: String,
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

impl NodeDb {
    /// Returns `Some(rules)` when the tenant has initialized persisted RBAC
    /// rules, or `None` when the tenant should use the built-in defaults.
    pub async fn load_rbac_rules(
        &self,
        tenant_id: Uuid,
        scope: &str,
    ) -> Result<Option<Vec<RbacRuleRow>>, sqlx::Error> {
        let init_row =
            sqlx::query("SELECT initialized FROM rbac_policy_state WHERE tenant_id = $1")
                .bind(tenant_id)
                .fetch_optional(&self.pool)
                .await?;

        let initialized: bool = init_row
            .map(|r| r.get::<bool, _>("initialized"))
            .unwrap_or(false);
        if !initialized {
            return Ok(None);
        }

        let rows = sqlx::query(
            "SELECT scope, role, resource, action
             FROM rbac_policy_rules
             WHERE tenant_id = $1 AND scope = $2
             ORDER BY role ASC, resource ASC, action ASC",
        )
        .bind(tenant_id)
        .bind(scope)
        .fetch_all(&self.pool)
        .await?;

        Ok(Some(
            rows.into_iter()
                .map(|r| RbacRuleRow {
                    scope: r.get("scope"),
                    role: r.get("role"),
                    resource: r.get("resource"),
                    action: r.get("action"),
                })
                .collect(),
        ))
    }

    /// Seeds default Casbin rules for a tenant the first time a policy is
    /// mutated, inside a transaction so concurrent callers never half-seed.
    pub async fn seed_rbac_rules_if_uninitialized(
        &self,
        tenant_id: Uuid,
        defaults: &[(String, String, String, String)],
    ) -> Result<(), sqlx::Error> {
        let mut tx = self.pool.begin().await?;
        let inserted = sqlx::query(
            "INSERT INTO rbac_policy_state (tenant_id, initialized)
             VALUES ($1, TRUE)
             ON CONFLICT (tenant_id) DO NOTHING",
        )
        .bind(tenant_id)
        .execute(&mut *tx)
        .await?;

        if inserted.rows_affected() > 0 {
            for (scope, role, resource, action) in defaults {
                sqlx::query(
                    "INSERT INTO rbac_policy_rules (tenant_id, scope, role, resource, action)
                     VALUES ($1, $2, $3, $4, $5)
                     ON CONFLICT DO NOTHING",
                )
                .bind(tenant_id)
                .bind(scope)
                .bind(role)
                .bind(resource)
                .bind(action)
                .execute(&mut *tx)
                .await?;
            }
        }
        tx.commit().await?;
        Ok(())
    }

    /// Replaces the persisted rules for one scope of a tenant with the
    /// policy list exported from the Casbin enforcer.
    pub async fn save_rbac_rules(
        &self,
        tenant_id: Uuid,
        scope: &str,
        rules: &[(String, String, String)],
    ) -> Result<(), sqlx::Error> {
        let mut tx = self.pool.begin().await?;
        sqlx::query(
            "INSERT INTO rbac_policy_state (tenant_id, initialized, updated_at)
             VALUES ($1, TRUE, NOW())
             ON CONFLICT (tenant_id) DO UPDATE SET initialized = TRUE, updated_at = NOW()",
        )
        .bind(tenant_id)
        .execute(&mut *tx)
        .await?;

        sqlx::query("DELETE FROM rbac_policy_rules WHERE tenant_id = $1 AND scope = $2")
            .bind(tenant_id)
            .bind(scope)
            .execute(&mut *tx)
            .await?;

        for (role, resource, action) in rules {
            sqlx::query(
                "INSERT INTO rbac_policy_rules (tenant_id, scope, role, resource, action)
                 VALUES ($1, $2, $3, $4, $5)
                 ON CONFLICT DO NOTHING",
            )
            .bind(tenant_id)
            .bind(scope)
            .bind(role)
            .bind(resource)
            .bind(action)
            .execute(&mut *tx)
            .await?;
        }

        tx.commit().await?;
        Ok(())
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
