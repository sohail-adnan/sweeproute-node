-- Standard Casbin policy rule table (MT-1), replacing the bespoke
-- rbac_policy_rules / rbac_policy_state tables from 0034_rbac_policies.sql.
--
-- Domain mapping:
--   tenant-scope rules  -> v1 = 'tenant:' || tenant_id
--   project-scope rules -> v1 = 'tenant:' || tenant_id || ':project:*'
CREATE TABLE IF NOT EXISTS casbin_rule (
    id    BIGSERIAL PRIMARY KEY,
    ptype VARCHAR NOT NULL,
    v0    VARCHAR NOT NULL DEFAULT '',
    v1    VARCHAR NOT NULL DEFAULT '',
    v2    VARCHAR NOT NULL DEFAULT '',
    v3    VARCHAR NOT NULL DEFAULT '',
    v4    VARCHAR NOT NULL DEFAULT '',
    v5    VARCHAR NOT NULL DEFAULT '',
    UNIQUE (ptype, v0, v1, v2, v3, v4, v5)
);

CREATE INDEX IF NOT EXISTS idx_casbin_rule_ptype_v1
    ON casbin_rule (ptype, v1);

-- Migrate any initialized tenant policies from the 0034 tables.
INSERT INTO casbin_rule (ptype, v0, v1, v2, v3, v4, v5)
SELECT
    'p',
    r.role,
    CASE r.scope
        WHEN 'tenant' THEN 'tenant:' || r.tenant_id::text
        WHEN 'project' THEN 'tenant:' || r.tenant_id::text || ':project:*'
    END,
    r.resource,
    r.action,
    '',
    ''
FROM rbac_policy_rules r
JOIN rbac_policy_state s ON s.tenant_id = r.tenant_id
WHERE s.initialized = TRUE
ON CONFLICT (ptype, v0, v1, v2, v3, v4, v5) DO NOTHING;
