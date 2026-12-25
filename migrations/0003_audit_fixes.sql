-- SweepRoute Node — Issue #1 Audit Hardening Migration

-- Real block-based deposit event ledger (replaces single tx_hash column; supports reorgs & idempotency)
CREATE TABLE IF NOT EXISTS deposit_events (
    id              UUID PRIMARY KEY,
    payment_id      UUID NOT NULL REFERENCES payments(id) ON DELETE CASCADE,
    chain_id        BIGINT NOT NULL,
    tx_hash         TEXT NOT NULL,
    log_index       INTEGER NOT NULL,
    block_number    BIGINT NOT NULL,
    amount          TEXT NOT NULL,
    removed         BOOLEAN NOT NULL DEFAULT false,
    created_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (chain_id, tx_hash, log_index)
);
CREATE INDEX IF NOT EXISTS idx_deposit_events_payment ON deposit_events(payment_id, removed);

-- TOTP replay protection (reject reusing the same 30s time step)
ALTER TABLE users
    ADD COLUMN IF NOT EXISTS last_totp_step BIGINT NOT NULL DEFAULT 0;

-- Track tenant ownership directly on sweep_batches (fixes cross-tenant GET /api/sweeps leak)
ALTER TABLE sweep_batches
    ADD COLUMN IF NOT EXISTS tenant_id UUID REFERENCES tenants(id) ON DELETE CASCADE,
    ADD COLUMN IF NOT EXISTS confirmed_at TIMESTAMPTZ;

-- Track exact DepositTerms committed in CREATE2 salt
ALTER TABLE deposit_addresses
    ADD COLUMN IF NOT EXISTS token_address TEXT NOT NULL DEFAULT '',
    ADD COLUMN IF NOT EXISTS expected_decimals SMALLINT NOT NULL DEFAULT 6,
    ADD COLUMN IF NOT EXISTS flat_fee_usd_micros INTEGER NOT NULL DEFAULT 1000000,
    ADD COLUMN IF NOT EXISTS platform_fee_bps SMALLINT NOT NULL DEFAULT 100,
    ADD COLUMN IF NOT EXISTS operator_fee_bps SMALLINT NOT NULL DEFAULT 0,
    ADD COLUMN IF NOT EXISTS min_gross_amount TEXT NOT NULL DEFAULT '0';
