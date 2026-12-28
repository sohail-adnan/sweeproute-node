-- Merchant-scoped RBAC needs an explicit user/project binding: the JWT
-- carries tenant_id + role but no project claim, so merchant_admin,
-- project_lead and viewer only get a Casbin grouping in a project domain
-- when a row here binds them to that project in the same tenant.
CREATE TABLE IF NOT EXISTS user_project_memberships (
    tenant_id   UUID NOT NULL REFERENCES tenants(id) ON DELETE CASCADE,
    user_id     UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    project_id  UUID NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    role        TEXT NOT NULL CHECK (role IN ('merchant_admin', 'project_lead', 'viewer')),
    PRIMARY KEY (tenant_id, user_id, project_id)
);

CREATE INDEX IF NOT EXISTS idx_user_project_memberships_user
    ON user_project_memberships (tenant_id, user_id);
