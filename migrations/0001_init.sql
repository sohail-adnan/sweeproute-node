-- SweepRoute Node — Unified Merchant & Operator PostgreSQL Schema (v1)

CREATE TABLE IF NOT EXISTS tenants (
    id                  UUID PRIMARY KEY,
    name                TEXT NOT NULL,
    mode                TEXT NOT NULL CHECK (mode IN ('merchant', 'operator', 'hybrid')),
    operator_collector  TEXT NOT NULL DEFAULT '0x0000000000000000000000000000000000000000',
    created_at          TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE IF NOT EXISTS users (
    id                  UUID PRIMARY KEY,
    tenant_id           UUID NOT NULL REFERENCES tenants(id) ON DELETE CASCADE,
    email               TEXT NOT NULL UNIQUE,
    password_hash       TEXT NOT NULL,
    role                TEXT NOT NULL CHECK (role IN ('root', 'operator_admin', 'merchant_admin', 'project_lead', 'viewer')),
    totp_secret_hex     TEXT,
    totp_enabled        BOOLEAN NOT NULL DEFAULT false,
    created_at          TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE IF NOT EXISTS projects (
    id                  UUID PRIMARY KEY,
    tenant_id           UUID NOT NULL REFERENCES tenants(id) ON DELETE CASCADE,
    name                TEXT NOT NULL,
    recipient_address   TEXT NOT NULL,
    fee_payer_mode      TEXT NOT NULL DEFAULT 'merchant_absorbs' CHECK (fee_payer_mode IN ('merchant_absorbs', 'customer_pays')),
    webhook_url         TEXT,
    webhook_secret      TEXT NOT NULL,
    api_key_hash        TEXT NOT NULL,
    operator_fee_bps    SMALLINT NOT NULL DEFAULT 0 CHECK (operator_fee_bps BETWEEN 0 AND 1500),
    created_at          TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE IF NOT EXISTS sweep_settings (
    id                          UUID PRIMARY KEY,
    project_id                  UUID NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    chain_id                    BIGINT NOT NULL CHECK (chain_id IN (8453, 84532, 56, 97, 728126428, 3428011674)),
    token_address               TEXT NOT NULL,
    token_symbol                TEXT NOT NULL,
    token_decimals              SMALLINT NOT NULL CHECK (token_decimals BETWEEN 0 AND 36),
    address_activation_balance  TEXT NOT NULL DEFAULT '0',
    min_sweep_amount            TEXT NOT NULL DEFAULT '0',
    max_sweep_wait_secs         INTEGER NOT NULL DEFAULT 21600 CHECK (max_sweep_wait_secs >= 60),
    fee_status                  TEXT NOT NULL DEFAULT 'planned' CHECK (fee_status IN ('planned', 'pending', 'live')),
    contract_rate_bps           SMALLINT NOT NULL DEFAULT 100,
    updated_at                  TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (project_id, chain_id, token_address)
);

CREATE TABLE IF NOT EXISTS deposit_addresses (
    id                  UUID PRIMARY KEY,
    project_id          UUID NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    chain_id            BIGINT NOT NULL,
    order_id            TEXT NOT NULL,
    order_id_bytes32    TEXT NOT NULL,
    salt                TEXT NOT NULL,
    recipient_address   TEXT NOT NULL,
    operator_collector  TEXT NOT NULL,
    deposit_address     TEXT NOT NULL,
    activated           BOOLEAN NOT NULL DEFAULT false,
    created_at          TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (project_id, chain_id, order_id)
);

CREATE TABLE IF NOT EXISTS payments (
    id                  UUID PRIMARY KEY,
    project_id          UUID NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    deposit_address_id  UUID NOT NULL REFERENCES deposit_addresses(id) ON DELETE CASCADE,
    chain_id            BIGINT NOT NULL,
    token_address       TEXT NOT NULL,
    token_symbol        TEXT NOT NULL,
    token_decimals      SMALLINT NOT NULL,
    base_amount         TEXT NOT NULL,
    expected_amount     TEXT NOT NULL,
    received_amount     TEXT NOT NULL DEFAULT '0',
    platform_fee        TEXT NOT NULL DEFAULT '0',
    operator_fee        TEXT NOT NULL DEFAULT '0',
    net_amount          TEXT NOT NULL DEFAULT '0',
    fee_payer_mode      TEXT NOT NULL CHECK (fee_payer_mode IN ('merchant_absorbs', 'customer_pays')),
    status              TEXT NOT NULL DEFAULT 'pending' CHECK (status IN ('pending', 'scanning', 'confirming', 'complete', 'expired', 'cancelled')),
    tx_hash             TEXT,
    log_index           INTEGER,
    expires_at          TIMESTAMPTZ NOT NULL,
    created_at          TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at          TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (chain_id, tx_hash, log_index)
);

CREATE TABLE IF NOT EXISTS sweep_batches (
    id                  UUID PRIMARY KEY,
    chain_id            BIGINT NOT NULL,
    status              TEXT NOT NULL DEFAULT 'queued' CHECK (status IN ('queued', 'submitted', 'confirmed', 'failed')),
    tx_hash             TEXT,
    item_count          INTEGER NOT NULL DEFAULT 0,
    created_at          TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE IF NOT EXISTS webhook_deliveries (
    id                  UUID PRIMARY KEY,
    project_id          UUID NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    event_type          TEXT NOT NULL,
    payload             JSONB NOT NULL,
    attempts            INTEGER NOT NULL DEFAULT 0,
    status              TEXT NOT NULL DEFAULT 'pending' CHECK (status IN ('pending', 'delivered', 'failed')),
    next_retry_at       TIMESTAMPTZ NOT NULL DEFAULT now(),
    created_at          TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE IF NOT EXISTS audit_logs (
    id                  BIGSERIAL PRIMARY KEY,
    tenant_id           UUID REFERENCES tenants(id) ON DELETE SET NULL,
    user_id             UUID REFERENCES users(id) ON DELETE SET NULL,
    action              TEXT NOT NULL,
    details             JSONB NOT NULL DEFAULT '{}'::jsonb,
    created_at          TIMESTAMPTZ NOT NULL DEFAULT now()
);
