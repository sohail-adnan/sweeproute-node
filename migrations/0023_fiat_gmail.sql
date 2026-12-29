-- Gmail bank-alert detection channel (feature `fiat-gmail`,
-- default-off): merchant/operator Gmail connections for payment
-- alert matching, plus the single-use OAuth state nonces.
--
-- Token values never live in this database. The connections
-- table holds only the secret-provider reference and
-- fingerprint for the OAuth tokens (the C13 rule, same as
-- webhook secrets and Shopify tokens); the values live in the
-- secret provider. No mail content is stored anywhere: a
-- connection row carries the connected address, the merchant's
-- sender allowlist and the poll watermark, nothing else.

CREATE TABLE IF NOT EXISTS fiat_mail_connections (
    id                  UUID PRIMARY KEY,
    tenant_id           UUID NOT NULL REFERENCES tenants(id) ON DELETE CASCADE,
    -- NULL: the operator's own connection. Set: a merchant's
    -- connection, owned by that project; the merchant manages
    -- it inside his own project scope, the operator sees health
    -- only.
    project_id          UUID REFERENCES projects(id) ON DELETE CASCADE,
    provider            TEXT NOT NULL DEFAULT 'gmail'
                        CHECK (provider IN ('gmail')),
    email_address       TEXT NOT NULL,
    access_token_ref    TEXT,
    access_token_fingerprint TEXT,
    refresh_token_ref   TEXT,
    refresh_token_fingerprint TEXT,
    token_expires_at    TIMESTAMPTZ,
    -- The merchant's alert sender allowlist: JSON array of
    -- {"sender": "...", "dkimDomain": "..."} pairs. An alert
    -- from any sender not listed here is ignored completely.
    allowlist           JSONB NOT NULL DEFAULT '[]'::jsonb,
    -- Gmail historyId watermark of the last successful poll.
    history_id          TEXT,
    status              TEXT NOT NULL DEFAULT 'connected'
                        CHECK (status IN ('connected', 'disconnected', 'broken')),
    last_polled_at      TIMESTAMPTZ,
    last_error          TEXT,
    created_at          TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at          TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- One connection per (tenant, scope): the operator scope is the
-- NULL project, which a plain UNIQUE would not dedupe.
CREATE UNIQUE INDEX IF NOT EXISTS idx_fiat_mail_connections_scope
    ON fiat_mail_connections
    (tenant_id, COALESCE(project_id, '00000000-0000-0000-0000-000000000000'::uuid));

CREATE INDEX IF NOT EXISTS idx_fiat_mail_connections_tenant
    ON fiat_mail_connections(tenant_id);

-- Single-use connect nonces: a row binds one connect attempt to
-- one tenant, one scope and one actor, and is deleted when
-- consumed (mirrors shopify_oauth_states).
CREATE TABLE IF NOT EXISTS fiat_mail_oauth_states (
    state       TEXT PRIMARY KEY,
    tenant_id   UUID NOT NULL REFERENCES tenants(id) ON DELETE CASCADE,
    project_id  UUID REFERENCES projects(id) ON DELETE CASCADE,
    actor_email TEXT NOT NULL,
    -- The PKCE verifier for this one connect attempt; the
    -- challenge went to Google, the verifier is presented at
    -- code exchange and the row is deleted on consumption.
    pkce_verifier TEXT NOT NULL,
    expires_at  TIMESTAMPTZ NOT NULL,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);
