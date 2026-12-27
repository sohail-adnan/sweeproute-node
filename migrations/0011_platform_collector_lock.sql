-- C30: lock the platform factory/collector pair into each deposit
-- at invoice creation. A later signed collector change applies to
-- new invoices only; existing deposits keep their locked factory
-- (committed in the CREATE2 salt) and collector forever. NULL means
-- a legacy deposit created before this migration, swept through
-- the operator's pinned factory exactly as before.
ALTER TABLE deposit_addresses
    ADD COLUMN IF NOT EXISTS factory_address TEXT,
    ADD COLUMN IF NOT EXISTS platform_collector TEXT;
