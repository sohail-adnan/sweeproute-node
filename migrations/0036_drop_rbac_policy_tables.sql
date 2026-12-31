-- Drop the bespoke 0034 RBAC policy rules table now that policies live in
-- the standard Casbin `casbin_rule` table (0035_casbin_rule.sql).
-- `rbac_policy_state` is intentionally retained as initialization bookkeeping
-- (one boolean per tenant, storing no policies) so a tenant whose admin
-- revokes every rule is not treated as uninitialized and re-seeded with
-- default privileges.
DROP TABLE IF EXISTS rbac_policy_rules;
