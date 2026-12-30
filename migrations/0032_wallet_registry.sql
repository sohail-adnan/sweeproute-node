-- Wallet registry persistence (MVP2 item H follow-on).
--
-- Why: the operator wallet registry (entries, the fee-pull
-- ledger, the fee-sweep attempt ledger and the registry audit
-- log) lived only in node memory. A restart lost registered
-- wallets, remaining allowances, the audit trail and — the
-- money-path defect — the fee-pull dedupe records the C45 fee
-- gate scans before confirming a fiat invoice: a restart
-- between a recorded pull and its confirmation could pull the
-- same invoice's fee twice. These four tables are the
-- registry's durable home; the node loads them at boot and
-- writes every mutation through before the mutation's caller
-- may act on it (a fee pull is durable before the gate lets
-- any path confirm).
--
-- Shape notes: registry timestamps are unix seconds assigned
-- by the registry itself, so they are stored as BIGINT
-- verbatim (exact round-trip, no clock reinterpretation).
-- Minor-unit amounts are BIGINT, as in every other money
-- table here. Enum-shaped fields are TEXT pinned by CHECK to
-- the registry's own vocabulary; the tagged payloads of the
-- verification and sweep-outcome variants live in the paired
-- columns beside them. No foreign keys: the registry treats
-- scope and merchant ids as opaque strings by design, and the
-- fee ledger must outlive any single project row. No extra
-- indexes: the only reads are the boot load (full ordered
-- scans) and the primary keys carry them.

CREATE TABLE IF NOT EXISTS wallet_registry_entries (
    wallet_id TEXT PRIMARY KEY,
    scope TEXT NOT NULL CHECK (scope IN ('operator', 'merchant')),
    merchant_id TEXT,
    kind TEXT NOT NULL CHECK (kind IN ('fiat', 'stablecoin')),
    rail TEXT CHECK (rail IN ('upi', 'iban', 'pix', 'promptpay',
                              'vietqr', 'paynow', 'duitnow', 'qrph', 'qris')),
    chain TEXT CHECK (chain IN ('base', 'bsc', 'bitcoin', 'solana')),
    identifier TEXT NOT NULL,
    currency TEXT NOT NULL,
    status TEXT NOT NULL CHECK (status IN ('unverified', 'verified',
                                           'active', 'paused')),
    verification TEXT NOT NULL CHECK (verification IN ('none', 'attestation',
                                                       'bank_evidence')),
    verification_by TEXT,
    verification_ref TEXT,
    verification_at BIGINT,
    limit_minor BIGINT,
    allowance_cap_minor BIGINT,
    allowance_remaining_minor BIGINT,
    allowance_reporting_enabled BOOLEAN NOT NULL DEFAULT FALSE,
    fee_sweep_threshold_minor BIGINT,
    fee_sweep_hard_cap_minor BIGINT,
    policy_epoch BIGINT NOT NULL DEFAULT 0,
    CHECK ((scope = 'merchant') = (merchant_id IS NOT NULL)),
    CHECK ((kind = 'fiat') = (rail IS NOT NULL)),
    CHECK ((kind = 'stablecoin') = (chain IS NOT NULL)),
    CHECK ((verification = 'attestation') = (verification_by IS NOT NULL)),
    CHECK ((verification = 'bank_evidence') = (verification_ref IS NOT NULL)),
    CHECK ((verification = 'none') = (verification_at IS NULL))
);

CREATE TABLE IF NOT EXISTS wallet_registry_audit (
    seq BIGINT PRIMARY KEY,
    actor TEXT NOT NULL,
    action TEXT NOT NULL,
    wallet_id TEXT NOT NULL,
    at BIGINT NOT NULL,
    detail TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS wallet_registry_fee_pulls (
    seq BIGINT PRIMARY KEY,
    wallet_id TEXT NOT NULL,
    payer_party TEXT NOT NULL,
    merchant_id TEXT,
    invoice_id TEXT,
    amount_minor BIGINT NOT NULL,
    fx_provider TEXT,
    fx_rate_date TEXT,
    fx_fetched_at BIGINT,
    fx_rate TEXT,
    source TEXT NOT NULL CHECK (source IN ('fiat_allowance_pull',
                                           'crypto_sweep_accrual')),
    settlement_tx_ref TEXT,
    settlement_at BIGINT,
    at BIGINT NOT NULL,
    CHECK ((fx_provider IS NULL) = (fx_rate IS NULL)),
    CHECK ((fx_provider IS NULL) = (fx_rate_date IS NULL)),
    CHECK ((fx_provider IS NULL) = (fx_fetched_at IS NULL)),
    CHECK ((settlement_tx_ref IS NULL) = (settlement_at IS NULL))
);

CREATE TABLE IF NOT EXISTS wallet_registry_fee_sweep_attempts (
    seq BIGINT PRIMARY KEY,
    wallet_id TEXT NOT NULL,
    collector TEXT NOT NULL,
    amount_minor BIGINT NOT NULL,
    outcome TEXT NOT NULL CHECK (outcome IN ('succeeded', 'failed')),
    outcome_detail TEXT NOT NULL,
    at BIGINT NOT NULL
);
