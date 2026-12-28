-- Foundation payouts (feature `payouts`, off by default).
--
-- Fixed port of the old 0014 draft, which could not run:
-- - the draft checked `checksum = recipient_checksum` on
--   foundation_payouts, a column that table does not have;
-- - the draft compared the TEXT amount with '0', which is
--   a text comparison, not a number check;
-- - the draft made recipient address globally UNIQUE and
--   also UNIQUE per tenant, so a second tenant could never
--   list the same address;
-- - migration numbers 0014 and 0015 are already used on
--   main, so this packet is 0016.
-- Testnet chains only, enforced in the table itself:
-- Base Sepolia (84532) and BSC Testnet (97). Mainnet ids
-- such as 1, 56 and 8453 can never be inserted.

CREATE TABLE IF NOT EXISTS foundation_recipients (
    id                  UUID PRIMARY KEY,
    tenant_id           UUID NOT NULL REFERENCES tenants(id) ON DELETE CASCADE,
    project_id          UUID NOT NULL,
    name                TEXT NOT NULL,
    address             TEXT NOT NULL,
    checksum            TEXT NOT NULL,
    added_at            TIMESTAMPTZ NOT NULL DEFAULT now(),
    added_by_user_id    UUID REFERENCES users(id) ON DELETE SET NULL,
    active              BOOLEAN NOT NULL DEFAULT true,
    UNIQUE (tenant_id, project_id, address)
);

CREATE TABLE IF NOT EXISTS foundation_payouts (
    id                      UUID PRIMARY KEY,
    tenant_id               UUID NOT NULL REFERENCES tenants(id) ON DELETE CASCADE,
    project_id              UUID NOT NULL,
    chain_id                BIGINT NOT NULL CHECK (chain_id IN (84532, 97)),
    token_address           TEXT NOT NULL CHECK (token_address ~ '^0x[0-9a-fA-F]{40}$'),
    token_symbol            TEXT NOT NULL,
    token_decimals          SMALLINT NOT NULL CHECK (token_decimals BETWEEN 0 AND 36),
    amount                  TEXT NOT NULL CHECK (amount ~ '^[1-9][0-9]*$'),
    recipient_address       TEXT NOT NULL CHECK (recipient_address ~ '^0x[0-9a-fA-F]{40}$'),
    recipient_checksum      TEXT NOT NULL,
    maker_user_id           UUID NOT NULL REFERENCES users(id),
    approver_user_id        UUID REFERENCES users(id),
    status                  TEXT NOT NULL DEFAULT 'draft'
        CHECK (status IN ('draft', 'approved', 'submitted', 'confirmed', 'failed')),
    idempotency_key         TEXT NOT NULL,
    otp_code_hash           TEXT,
    otp_expires_at          TIMESTAMPTZ,
    otp_used_at             TIMESTAMPTZ,
    tx_hash                 TEXT,
    tx_confirmed_at         TIMESTAMPTZ,
    error_message           TEXT,
    created_at              TIMESTAMPTZ NOT NULL DEFAULT now(),
    approved_at             TIMESTAMPTZ,
    submitted_at            TIMESTAMPTZ,
    updated_at              TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (tenant_id, idempotency_key),
    CHECK (approver_user_id IS NULL OR approver_user_id <> maker_user_id)
);

CREATE INDEX IF NOT EXISTS idx_foundation_payouts_tenant_status
    ON foundation_payouts (tenant_id, status);
CREATE INDEX IF NOT EXISTS idx_foundation_payouts_project
    ON foundation_payouts (tenant_id, project_id);
CREATE INDEX IF NOT EXISTS idx_foundation_recipients_tenant
    ON foundation_recipients (tenant_id, active);
