//! User/project membership binding for merchant-scoped RBAC.

use super::records::{execute_affected, fetch_all_mapped, fetch_optional_mapped, row_get};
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
        fetch_optional_mapped(
            &self.pool,
            sqlx::query(
                "SELECT tenant_id, user_id, project_id, role
             FROM user_project_memberships
             WHERE tenant_id = $1 AND user_id = $2 AND project_id = $3",
            )
            .bind(tenant_id)
            .bind(user_id)
            .bind(project_id),
            |r| {
                row_get!(r => ProjectMembership {
                    tenant_id,
                    user_id,
                    project_id,
                    role,
                })
            },
        )
        .await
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
        execute_affected(
            &self.pool,
            sqlx::query(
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
            .bind(role),
        )
        .await
    }

    pub async fn list_tenant_memberships(
        &self,
        tenant_id: Uuid,
    ) -> Result<Vec<ProjectMembership>, sqlx::Error> {
        fetch_all_mapped(
            &self.pool,
            sqlx::query(
                "SELECT tenant_id, user_id, project_id, role
             FROM user_project_memberships
             WHERE tenant_id = $1
             ORDER BY user_id ASC, project_id ASC",
            )
            .bind(tenant_id),
            |r| {
                row_get!(r => ProjectMembership {
                    tenant_id,
                    user_id,
                    project_id,
                    role,
                })
            },
        )
        .await
    }

    pub async fn delete_membership(
        &self,
        tenant_id: Uuid,
        user_id: Uuid,
        project_id: Uuid,
    ) -> Result<bool, sqlx::Error> {
        execute_affected(
            &self.pool,
            sqlx::query(
                "DELETE FROM user_project_memberships WHERE tenant_id = $1 AND user_id = $2 AND project_id = $3",
            )
            .bind(tenant_id)
            .bind(user_id)
            .bind(project_id),
        )
        .await
    }
}
