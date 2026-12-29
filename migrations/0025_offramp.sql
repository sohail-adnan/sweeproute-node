-- Merchant one-click off-ramp (feature `offramp`, default-off):
-- a merchant's stablecoin leaves his contract wallet for his
-- OWN exchange account, is sold for fiat there, and the fiat is
-- withdrawn to his registered bank account.
--
-- Two tables, each justified in the design
-- (sweeproute-offramp-20261230/DESIGN.md):
-- - offramp_connections: exchange-account state per merchant
--   project (adapter profile, key REFERENCE, bank identity,
--   sell rule, maker-checker change control with cooling).
--   The API key value never lives here — only its secret://
--   reference (the C13 rule, same as webhook secrets).
-- - offramp_jobs: one durable row per conversion job. A job
--   is a multi-hour, multi-system process; its stage, the
--   four external ids (chain tx, venue deposit, sell order,
--   fiat withdrawal) and the final amounts are money state
--   and must be provable stage by stage. Stage HISTORY is
--   the existing audit_logs table, not a third table.

CREATE TABLE IF NOT EXISTS offramp_connections (
    id                  UUID PRIMARY KEY,
    tenant_id           UUID NOT NULL REFERENCES tenants(id) ON DELETE CASCADE,
    project_id          UUID NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    -- Adapter profile name (the documented fixture shape
    -- today; a named venue profile when a real mapping lands).
    exchange_profile    TEXT NOT NULL,
    base_url            TEXT NOT NULL,
    -- secret:// reference only, never a key value.
    api_key_ref         TEXT NOT NULL,
    -- The registered bank account in two vocabularies: the
    -- wallet-registry entry (human-meaningful IBAN identity)
    -- and the venue-side bank id the adapter sends. They name
    -- one account and change together, through maker-checker.
    bank_wallet_entry_id TEXT NOT NULL,
    exchange_bank_id    TEXT NOT NULL,
    fiat_currency       TEXT NOT NULL,
    sell_rule           TEXT NOT NULL DEFAULT 'market'
                        CHECK (sell_rule IN ('market', 'limit')),
    limit_floor_rate    TEXT,
    -- Optional per-connection daily cap in token minor units;
    -- the central config cap also applies, the lower wins.
    daily_cap_minor     BIGINT,
    status              TEXT NOT NULL DEFAULT 'active'
                        CHECK (status IN ('active', 'paused')),
    -- Maker-checker change control: a bank or key change is
    -- proposed by one project member, approved by a second,
    -- and usable only after the cooling period from approval.
    pending_bank_wallet_entry_id TEXT,
    pending_exchange_bank_id     TEXT,
    pending_api_key_ref          TEXT,
    pending_proposed_by          TEXT,
    pending_proposed_at          TIMESTAMPTZ,
    pending_effective_at         TIMESTAMPTZ,
    created_at          TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at          TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- One connection per merchant project.
CREATE UNIQUE INDEX IF NOT EXISTS idx_offramp_connections_project
    ON offramp_connections (project_id);

CREATE TABLE IF NOT EXISTS offramp_jobs (
    id                  UUID PRIMARY KEY,
    tenant_id           UUID NOT NULL REFERENCES tenants(id) ON DELETE CASCADE,
    project_id          UUID NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    connection_id       UUID NOT NULL REFERENCES offramp_connections(id),
    wallet_entry_id     TEXT NOT NULL,
    wallet_address      TEXT NOT NULL,
    chain_id            BIGINT NOT NULL,
    asset               TEXT NOT NULL,
    network             TEXT NOT NULL,
    decimals            INTEGER NOT NULL,
    amount_minor        BIGINT NOT NULL,
    fiat_currency       TEXT NOT NULL,
    sell_rule           TEXT NOT NULL CHECK (sell_rule IN ('market', 'limit')),
    limit_floor_rate    TEXT,
    -- Snapshotted at the click: the only destination this
    -- job's withdrawal can name.
    exchange_bank_id    TEXT NOT NULL,
    deposit_address     TEXT NOT NULL,
    deposit_memo        TEXT,
    estimate_rate       TEXT,
    estimate_fiat_minor BIGINT,
    estimate_fee_minor  BIGINT,
    transfer_tx_hash    TEXT,
    exchange_deposit_id TEXT,
    credited_amount_minor BIGINT,
    sell_order_id       TEXT,
    gross_fiat_minor    BIGINT,
    trading_fee_fiat_minor BIGINT,
    net_fiat_minor      BIGINT,
    withdrawal_id       TEXT,
    withdrawal_fee_fiat_minor BIGINT,
    final_fiat_minor    BIGINT,
    stage               TEXT NOT NULL DEFAULT 'awaiting_transfer'
                        CHECK (stage IN ('awaiting_transfer', 'transfer_submitted',
                                         'credited', 'sell_placed', 'sold',
                                         'withdrawal_requested', 'completed')),
    failed_stage        TEXT,
    failure_reason      TEXT,
    created_at          TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at          TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX IF NOT EXISTS idx_offramp_jobs_project_created
    ON offramp_jobs (project_id, created_at);
CREATE INDEX IF NOT EXISTS idx_offramp_jobs_stage
    ON offramp_jobs (stage);
