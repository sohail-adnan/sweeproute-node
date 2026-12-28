-- Foundation Payouts Module - Crypto payouts + maker-checker + email OTP + recipient allowlist

-- Recipient allowlist with checksum and change delay
CREATE TABLE IF NOT EXISTS foundation_recipients (
    id                  UUID PRIMARY KEY,
    name                TEXT NOT NULL,
    address             TEXT NOT NULL UNIQUE,
    checksum            TEXT NOT NULL, -- sha256 hex of address normalized (lowercase, 0x prefix)
    added_at            TIMESTAMPTZ NOT NULL DEFAULT now(),
    added_by_user_id    UUID REFERENCES users(id) ON DELETE SET NULL,
    tenant_id           UUID NOT NULL REFERENCES tenants(id) ON DELETE CASCADE,
    active              BOOLEAN NOT NULL DEFAULT true,
    UNIQUE (tenant_id, address)
);

-- Payout lifecycle with maker-checker and OTP
CREATE TABLE IF NOT EXISTS foundation_payouts (
    id                      UUID PRIMARY KEY,
    tenant_id               UUID NOT NULL REFERENCES tenants(id) ON DELETE CASCADE,
    chain_id                BIGINT NOT NULL CHECK (chain_id IN (84532, 97)), -- Testnets only (Base Sepolia, BSC Testnet)
    token_address           TEXT NOT NULL,
    token_symbol            TEXT NOT NULL,
    token_decimals          SMALLINT NOT NULL CHECK (token_decimals BETWEEN 0 AND 36),
    amount                  TEXT NOT NULL, -- Bigint string, always positive
    recipient_address       TEXT NOT NULL,
    recipient_checksum      TEXT NOT NULL,
    maker_user_id           UUID NOT NULL REFERENCES users(id) ON DELETE SET NULL,
    approver_user_id        UUID REFERENCES users(id) ON DELETE SET NULL, -- NULL until approved
    status                  TEXT NOT NULL DEFAULT 'draft' CHECK (status IN ('draft', 'approved', 'submitted', 'confirmed', 'failed')),
    idempotency_key         TEXT NOT NULL UNIQUE,
    otp_verified            BOOLEAN NOT NULL DEFAULT false,
    otp_verified_at         TIMESTAMPTZ,
    otp_secret_ref          TEXT, -- Secret manager reference for OTP secret
    tx_hash                 TEXT,
    tx_confirmed_at         TIMESTAMPTZ,
    error_message           TEXT,
    created_at              TIMESTAMPTZ NOT NULL DEFAULT now(),
    approved_at             TIMESTAMPTZ,
    submitted_at            TIMESTAMPTZ,
    updated_at              TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (tenant_id, idempotency_key),
    CHECK (amount > '0'),
    CHECK (checksum = recipient_checksum)
);

-- OTP tracking for replay prevention
CREATE TABLE IF NOT EXISTS foundation_otp_events (
    id                      UUID PRIMARY KEY,
    payout_id               UUID NOT NULL REFERENCES foundation_payouts(id) ON DELETE CASCADE,
    user_id                 UUID NOT NULL REFERENCES users(id) ON DELETE SET NULL,
    otp_code_hash           TEXT NOT NULL, -- SHA256 of OTP code
    verified_at             TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (payout_id, otp_code_hash)
);

-- Index for efficient queries
CREATE INDEX IF NOT EXISTS idx_foundation_payouts_tenant_status ON foundation_payouts(tenant_id, status);
CREATE INDEX IF NOT EXISTS idx_foundation_payouts_idempotency ON foundation_payouts(idempotency_key);
CREATE INDEX IF NOT EXISTS idx_foundation_payouts_maker ON foundation_payouts(maker_user_id);
CREATE INDEX IF NOT EXISTS idx_foundation_payouts_approver ON foundation_payouts(approver_user_id);
CREATE INDEX IF NOT EXISTS idx_foundation_recipients_tenant ON foundation_recipients(tenant_id, active);
CREATE INDEX IF NOT EXISTS idx_foundation_otp_payout ON foundation_otp_events(payout_id);

-- Update trigger for foundation_payouts.updated_at
CREATE OR REPLACE FUNCTION update_foundation_payouts_updated_at()
RETURNS TRIGGER AS $$
BEGIN
    NEW.updated_at = now();
    RETURN NEW;
END;
$$ LANGUAGE plpgsql;

CREATE TRIGGER trigger_foundation_payouts_updated_at
    BEFORE UPDATE ON foundation_payouts
    FOR EACH ROW EXECUTE FUNCTION update_foundation_payouts_updated_at();
