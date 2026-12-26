-- Pending TOTP replacement (issue #7 remainder; CONTRACTS.md C10.E2, C13).
-- Replacing enabled 2FA stages the new secret in the file secret provider;
-- the database stores only its secret:// reference, SHA-256 fingerprint and
-- a 10-minute expiry. The active reference stays valid until the pending
-- code is verified and promotion swaps the references atomically.
-- No secret value column is added.
ALTER TABLE users
    ADD COLUMN IF NOT EXISTS totp_pending_secret_ref TEXT
        CHECK (totp_pending_secret_ref IS NULL OR totp_pending_secret_ref LIKE 'secret://file/%'),
    ADD COLUMN IF NOT EXISTS totp_pending_secret_fingerprint TEXT,
    ADD COLUMN IF NOT EXISTS totp_pending_expires_at TIMESTAMPTZ;
