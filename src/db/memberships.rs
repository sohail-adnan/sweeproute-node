//! User/project membership binding for merchant-scoped RBAC.

use super::{NodeDb, Row, Uuid};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectMembership {
    pub tenant_id: Uuid,
    pub user_id: Uuid,
    pub project_id: Uuid,
    pub role: String,
}

impl NodeDb {
    pub async fn get_membership(
        &self,
        tenant_id: Uuid,
        user_id: Uuid,
        project_id: Uuid,
    ) -> Result<Option<ProjectMembership>, sqlx::Error> {
        let row = sqlx::query(
            "SELECT tenant_id, user_id, project_id, role
             FROM user_project_memberships
             WHERE tenant_id = $1 AND user_id = $2 AND project_id = $3",
        )
        .bind(tenant_id)
        .bind(user_id)
        .bind(project_id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.as_ref().map(|r| ProjectMembership {
            tenant_id: r.get("tenant_id"),
            user_id: r.get("user_id"),
            project_id: r.get("project_id"),
            role: r.get("role"),
        }))
    }

    /// Insert or update a membership only when both the user and project
    /// belong to the same tenant; returns false on a cross-tenant binding.
    pub async fn upsert_membership(
        &self,
        tenant_id: Uuid,
        user_id: Uuid,
        project_id: Uuid,
        role: &str,
    ) -> Result<bool, sqlx::Error> {
        let result = sqlx::query(
            "INSERT INTO user_project_memberships (tenant_id, user_id, project_id, role)
             SELECT $1, $2, $3, $4
             WHERE EXISTS (SELECT 1 FROM users WHERE id = $2 AND tenant_id = $1)
               AND EXISTS (SELECT 1 FROM projects WHERE id = $3 AND tenant_id = $1)
             ON CONFLICT (tenant_id, user_id, project_id)
             DO UPDATE SET role = EXCLUDED.role",
        )
        .bind(tenant_id)
        .bind(user_id)
        .bind(project_id)
        .bind(role)
        .execute(&self.pool)
        .await?;
        Ok(result.rows_affected() > 0)
    }

    pub async fn list_tenant_memberships(
        &self,
        tenant_id: Uuid,
    ) -> Result<Vec<ProjectMembership>, sqlx::Error> {
        let rows = sqlx::query(
            "SELECT tenant_id, user_id, project_id, role
             FROM user_project_memberships
             WHERE tenant_id = $1
             ORDER BY user_id ASC, project_id ASC",
        )
        .bind(tenant_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|r| ProjectMembership {
                tenant_id: r.get("tenant_id"),
                user_id: r.get("user_id"),
                project_id: r.get("project_id"),
                role: r.get("role"),
            })
            .collect())
    }

    pub async fn delete_membership(
        &self,
        tenant_id: Uuid,
        user_id: Uuid,
        project_id: Uuid,
    ) -> Result<bool, sqlx::Error> {
        let res = sqlx::query(
            "DELETE FROM user_project_memberships WHERE tenant_id = $1 AND user_id = $2 AND project_id = $3",
        )
        .bind(tenant_id)
        .bind(user_id)
        .bind(project_id)
        .execute(&self.pool)
        .await?;
        Ok(res.rows_affected() > 0)
    }
}
