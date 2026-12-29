-- Shopify product integration (feature `shopify`, default-off):
-- shop registrations and OAuth install state.
--
-- Token values never live in this database. The shops table holds
-- only the secret-provider reference and fingerprint for the
-- access and refresh tokens (the C13 rule, same as webhook
-- secrets); the values live in the secret provider.

CREATE TABLE IF NOT EXISTS shopify_shops (
    id                          UUID PRIMARY KEY,
    tenant_id                   UUID NOT NULL REFERENCES tenants(id) ON DELETE CASCADE,
    shop_domain                 TEXT NOT NULL,
    access_token_ref            TEXT,
    access_token_fingerprint    TEXT,
    refresh_token_ref           TEXT,
    refresh_token_fingerprint   TEXT,
    scopes                      TEXT NOT NULL DEFAULT '',
    token_expires_at            TIMESTAMPTZ,
    status                      TEXT NOT NULL DEFAULT 'connected'
                                CHECK (status IN ('connected', 'disconnected')),
    project_id                  UUID REFERENCES projects(id) ON DELETE SET NULL,
    chain_id                    BIGINT,
    created_at                  TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at                  TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (tenant_id, shop_domain)
);

CREATE INDEX IF NOT EXISTS idx_shopify_shops_domain
    ON shopify_shops(shop_domain);

-- Single-use install nonces: a row binds one install attempt to
-- one tenant and one shop, and is deleted when consumed.
CREATE TABLE IF NOT EXISTS shopify_oauth_states (
    state       TEXT PRIMARY KEY,
    tenant_id   UUID NOT NULL REFERENCES tenants(id) ON DELETE CASCADE,
    shop_domain TEXT NOT NULL,
    expires_at  TIMESTAMPTZ NOT NULL,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);
