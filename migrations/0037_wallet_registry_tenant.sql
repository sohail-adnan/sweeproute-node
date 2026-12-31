-- Wallet registry tenant closure (audit item G-5, DESIGN §2 D2, §4).
--
-- Adds tenant_id UUID to the four wallet registry tables so registry
-- entries, fee pulls, sweep attempts, and audit rows carry their owning
-- tenant and can be scoped per tenant without node-global leaks.
-- Keeps merchant_id (the project binding) intact: tenant and project
-- are distinct facts and both are recorded.

ALTER TABLE wallet_registry_entries
    ADD COLUMN IF NOT EXISTS tenant_id UUID;

ALTER TABLE wallet_registry_fee_pulls
    ADD COLUMN IF NOT EXISTS tenant_id UUID;

ALTER TABLE wallet_registry_fee_sweep_attempts
    ADD COLUMN IF NOT EXISTS tenant_id UUID;

ALTER TABLE wallet_registry_audit
    ADD COLUMN IF NOT EXISTS tenant_id UUID;

-- Backfill merchant entries from projects.tenant_id via merchant_id = projects.id::text.
UPDATE wallet_registry_entries e
SET tenant_id = p.tenant_id
FROM projects p
WHERE e.tenant_id IS NULL
  AND e.scope = 'merchant'
  AND e.merchant_id = p.id::text;

-- Backfill operator entries and any unresolvable merchant entries to the node's first (setup) tenant.
UPDATE wallet_registry_entries
SET tenant_id = (SELECT id FROM tenants ORDER BY created_at ASC LIMIT 1)
WHERE tenant_id IS NULL;

-- Backfill fee pulls: merchant_id -> projects.tenant_id, else wallet_registry_entries.tenant_id, else setup tenant.
UPDATE wallet_registry_fee_pulls fp
SET tenant_id = COALESCE(
    (SELECT p.tenant_id FROM projects p WHERE fp.merchant_id = p.id::text LIMIT 1),
    (SELECT e.tenant_id FROM wallet_registry_entries e WHERE e.wallet_id = fp.wallet_id LIMIT 1),
    (SELECT id FROM tenants ORDER BY created_at ASC LIMIT 1)
)
WHERE fp.tenant_id IS NULL;

-- Backfill fee sweep attempts from wallet_registry_entries.tenant_id, else setup tenant.
UPDATE wallet_registry_fee_sweep_attempts a
SET tenant_id = COALESCE(
    (SELECT e.tenant_id FROM wallet_registry_entries e WHERE e.wallet_id = a.wallet_id LIMIT 1),
    (SELECT id FROM tenants ORDER BY created_at ASC LIMIT 1)
)
WHERE a.tenant_id IS NULL;

-- Backfill audit rows from wallet_registry_entries.tenant_id, else setup tenant.
UPDATE wallet_registry_audit au
SET tenant_id = COALESCE(
    (SELECT e.tenant_id FROM wallet_registry_entries e WHERE e.wallet_id = au.wallet_id LIMIT 1),
    (SELECT id FROM tenants ORDER BY created_at ASC LIMIT 1)
)
WHERE au.tenant_id IS NULL;
