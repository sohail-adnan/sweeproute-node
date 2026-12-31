-- Per-tenant Casbin RBAC policy rules (story U4).
-- When a tenant has no row in rbac_policy_state, src/rbac.rs uses its
-- built-in default Casbin policy matrix; once initialized or edited via
-- Casbin's policy management API, the tenant's active `p` rules live
-- here and are loaded into the Casbin enforcer on every check.
CREATE TABLE IF NOT EXISTS rbac_policy_rules (
    tenant_id UUID NOT NULL REFERENCES tenants(id) ON DELETE CASCADE,
    scope     TEXT NOT NULL CHECK (scope IN ('tenant', 'project')),
    role      TEXT NOT NULL CHECK (role IN ('root', 'operator_admin', 'merchant_admin', 'project_lead', 'viewer')),
    resource  TEXT NOT NULL,
    action    TEXT NOT NULL,
    PRIMARY KEY (tenant_id, scope, role, resource, action)
);

CREATE TABLE IF NOT EXISTS rbac_policy_state (
    tenant_id   UUID PRIMARY KEY REFERENCES tenants(id) ON DELETE CASCADE,
    initialized BOOLEAN NOT NULL DEFAULT TRUE,
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
