-- Whop fiat-gateway adapter (feature fiat-whop, CONTRACTS C39).
-- One connection per merchant project holding the merchant's
-- OWN Whop account; sessions bind unified checkouts to Whop
-- checkout configurations; webhook deliveries are deduplicated
-- per connection; the ledger records refunds and disputes as
-- first-class states. Credentials are secret:// references
-- only — no key or webhook-secret value ever lands in the DB.
-- Justification for every table and index: design §4
-- (~/workspace/sweeproute-whop-adapter-20261230/DESIGN.md).

CREATE TABLE IF NOT EXISTS whop_connections (
    id UUID PRIMARY KEY,
    tenant_id UUID NOT NULL REFERENCES tenants(id),
    project_id UUID NOT NULL REFERENCES projects(id),
    account_id TEXT NOT NULL,
    api_key_ref TEXT NOT NULL,
    webhook_secret_ref TEXT NOT NULL,
    category TEXT NOT NULL,
    category_note TEXT,
    status TEXT NOT NULL DEFAULT 'active'
        CHECK (status IN ('active', 'disconnected')),
    terms_version INTEGER NOT NULL,
    terms_acknowledged_at TIMESTAMPTZ NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (project_id)
);

CREATE TABLE IF NOT EXISTS whop_sessions (
    id UUID PRIMARY KEY,
    tenant_id UUID NOT NULL REFERENCES tenants(id),
    project_id UUID NOT NULL REFERENCES projects(id),
    connection_id UUID NOT NULL REFERENCES whop_connections(id),
    unified_checkout_id UUID NOT NULL REFERENCES unified_checkouts(id),
    fiat_invoice_id UUID NOT NULL REFERENCES fiat_invoices(id),
    checkout_configuration_id TEXT,
    whop_payment_id TEXT,
    amount_minor BIGINT NOT NULL,
    currency TEXT NOT NULL,
    purchase_url TEXT,
    status TEXT NOT NULL DEFAULT 'created'
        CHECK (status IN ('created', 'pending', 'paid', 'failed', 'refunded',
                          'disputed', 'dispute_won', 'dispute_lost', 'needs_review',
                          'fee_owed')),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- One live session per checkout (the PR 311 double-pay guard):
-- a retry returns the live session instead of paying twice.
CREATE UNIQUE INDEX IF NOT EXISTS whop_sessions_one_live_per_checkout
    ON whop_sessions (unified_checkout_id)
    WHERE status IN ('created', 'pending', 'fee_owed');

CREATE TABLE IF NOT EXISTS whop_webhook_events (
    id UUID PRIMARY KEY,
    connection_id UUID NOT NULL REFERENCES whop_connections(id),
    webhook_id TEXT NOT NULL,
    event_type TEXT NOT NULL,
    body_sha256 TEXT NOT NULL,
    outcome TEXT NOT NULL
        CHECK (outcome IN ('applied', 'duplicate', 'ignored_not_ours', 'unmatched')),
    received_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (connection_id, webhook_id)
);

CREATE TABLE IF NOT EXISTS whop_ledger_events (
    id UUID PRIMARY KEY,
    tenant_id UUID NOT NULL REFERENCES tenants(id),
    project_id UUID NOT NULL REFERENCES projects(id),
    session_id UUID REFERENCES whop_sessions(id),
    kind TEXT NOT NULL
        CHECK (kind IN ('refund', 'dispute_opened', 'dispute_updated',
                        'dispute_won', 'dispute_lost', 'dispute_alert')),
    provider_object_id TEXT,
    amount_minor BIGINT,
    currency TEXT,
    dispute_status TEXT,
    origin TEXT NOT NULL CHECK (origin IN ('provider', 'merchant')),
    idempotency_key TEXT,
    detail TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- Named-query indexes only: sessions by checkout (the public
-- session route), sessions by connection (project lists),
-- ledger by session (session detail and project lists).
CREATE INDEX IF NOT EXISTS idx_whop_sessions_checkout
    ON whop_sessions (unified_checkout_id);
CREATE INDEX IF NOT EXISTS idx_whop_sessions_connection
    ON whop_sessions (connection_id, created_at DESC);
CREATE INDEX IF NOT EXISTS idx_whop_ledger_session
    ON whop_ledger_events (session_id, created_at DESC);

-- 'whop' becomes a first-class way to close a unified checkout
-- (the migration 0026 pattern: drop and re-add the CHECK with
-- the full current vocabulary plus the new value).
ALTER TABLE unified_checkouts
    DROP CONSTRAINT IF EXISTS unified_checkouts_closed_via_check;
ALTER TABLE unified_checkouts
    ADD CONSTRAINT unified_checkouts_closed_via_check
    CHECK (closed_via IN ('crypto', 'fiat', 'card_onramp', 'whop'));

ALTER TABLE unified_checkout_duplicates
    DROP CONSTRAINT IF EXISTS unified_checkout_duplicates_via_check;
ALTER TABLE unified_checkout_duplicates
    ADD CONSTRAINT unified_checkout_duplicates_via_check
    CHECK (via IN ('crypto', 'fiat', 'card_onramp', 'whop'));

-- No fiat_invoices change: `confirmation_method` is free text
-- by design (migration 0020); the Whop confirm records the
-- method 'whop' through the existing confirm path.
