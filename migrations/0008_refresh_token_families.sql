-- Refresh-token rotation with replay revocation (issue #30).
-- Only SHA-256 hashes of opaque refresh tokens are stored. Rotated tokens are
-- retained until family expiry so replay of an old token can be detected and
-- revoke the whole family.
CREATE TABLE IF NOT EXISTS refresh_token_families (
    id            UUID PRIMARY KEY,
    tenant_id     UUID NOT NULL REFERENCES tenants(id) ON DELETE CASCADE,
    user_id       UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    created_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
    expires_at    TIMESTAMPTZ NOT NULL,
    revoked_at    TIMESTAMPTZ,
    revoke_reason TEXT
);
CREATE INDEX IF NOT EXISTS idx_refresh_families_user
    ON refresh_token_families(user_id, revoked_at);

CREATE TABLE IF NOT EXISTS refresh_tokens (
    id         UUID PRIMARY KEY,
    family_id  UUID NOT NULL REFERENCES refresh_token_families(id) ON DELETE CASCADE,
    token_hash TEXT NOT NULL UNIQUE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    expires_at TIMESTAMPTZ NOT NULL,
    used_at    TIMESTAMPTZ
);
CREATE INDEX IF NOT EXISTS idx_refresh_tokens_family ON refresh_tokens(family_id);
