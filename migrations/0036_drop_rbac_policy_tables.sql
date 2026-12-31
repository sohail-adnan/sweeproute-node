-- Drop the bespoke 0034 RBAC policy tables now that policies live in
-- the standard Casbin `casbin_rule` table (0035_casbin_rule.sql).
DROP TABLE IF EXISTS rbac_policy_rules;
DROP TABLE IF EXISTS rbac_policy_state;
