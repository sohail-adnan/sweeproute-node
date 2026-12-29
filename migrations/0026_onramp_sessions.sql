-- Embedded card on-ramp (feature `onramp-embed`, default-off):
-- one row per card session created inside a unified checkout,
-- plus one row per provider webhook delivery.
--
-- Why these tables exist (the design's named justification):
-- the binding (our session id = the provider's partnerOrderId,
-- the merchant's destination wallet, the amount snapshot) must
-- survive node restarts and must be matchable by the chain
-- watcher when the delivery lands. The earlier card-onramp
-- boundary (PR 211/259) kept sessions in memory and was
-- explicitly scoped as a boundary proof; a real checkout path
-- cannot lose a paid session to a restart. Amounts are
-- snapshotted here because the provider session is created
-- against them: the fiat amount from the invoice, the expected
-- crypto amount from the payment. The platform fee is NOT
-- copied or recomputed — it stays on the payment/invoice, as
-- with the unified checkout table itself.
--
-- `onramp_webhook_events` stores only the SHA-256 of each raw
-- webhook body, never the body: it is the byte-level
-- idempotency anchor (the provider gives no unique delivery
-- id; the same event can be delivered more than once).
--
-- The unified checkout's `closed_via` vocabulary gains
-- 'card_onramp': the card rail is a third way to close the
-- same checkout, through the same exactly-once close path.

ALTER TABLE unified_checkouts
    DROP CONSTRAINT IF EXISTS unified_checkouts_closed_via_check;
ALTER TABLE unified_checkouts
    ADD CONSTRAINT unified_checkouts_closed_via_check
    CHECK (closed_via IN ('crypto', 'fiat', 'card_onramp'));

ALTER TABLE unified_checkout_duplicates
    DROP CONSTRAINT IF EXISTS unified_checkout_duplicates_via_check;
ALTER TABLE unified_checkout_duplicates
    ADD CONSTRAINT unified_checkout_duplicates_via_check
    CHECK (via IN ('crypto', 'fiat', 'card_onramp'));

CREATE TABLE IF NOT EXISTS onramp_sessions (
    id                    UUID PRIMARY KEY,
    unified_checkout_id   UUID NOT NULL REFERENCES unified_checkouts(id) ON DELETE CASCADE,
    payment_id            UUID NOT NULL REFERENCES payments(id) ON DELETE CASCADE,
    project_id            UUID NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    tenant_id             UUID NOT NULL REFERENCES tenants(id) ON DELETE CASCADE,
    provider              TEXT NOT NULL,
    -- The provider's order id; known once a webhook or a status
    -- read reports it. Correlation is by OUR id (the row's own
    -- id is the partnerOrderId we send), never by this column.
    provider_order_id     TEXT,
    destination_address   TEXT NOT NULL,
    chain_id              BIGINT NOT NULL,
    token_address         TEXT NOT NULL,
    asset                 TEXT NOT NULL,
    fiat_currency         TEXT NOT NULL,
    fiat_amount_minor     BIGINT NOT NULL,
    -- Minor units as TEXT (u128-safe), the house pattern used
    -- for payment amounts.
    expected_crypto_minor TEXT NOT NULL,
    delivered_crypto_minor TEXT,
    -- What the provider CLAIMS it delivered (its webhook/status
    -- amount), kept separate from the watcher-observed amount.
    provider_claimed_minor TEXT,
    claim_mismatch        BOOLEAN NOT NULL DEFAULT false,
    fee_bearer            TEXT NOT NULL CHECK (fee_bearer IN ('payer', 'merchant')),
    status                TEXT NOT NULL DEFAULT 'created'
                          CHECK (status IN ('created', 'provider_settled', 'closed',
                                            'needs_review', 'failed', 'expired', 'refunded')),
    -- The watcher-observed arrival (one delivery is expected;
    -- a second one moves the session to needs_review).
    arrival_tx_hash       TEXT,
    arrival_log_index     BIGINT,
    arrival_block         BIGINT,
    arrival_at            TIMESTAMPTZ,
    arrival_confirmed     BOOLEAN NOT NULL DEFAULT false,
    -- Set when the provider claimed settlement but the session
    -- window lapsed with no confirmed arrival.
    settled_unarrived     BOOLEAN NOT NULL DEFAULT false,
    -- Set when an arrival that closed the checkout is later
    -- removed by a chain reorganisation.
    reorg_after_close     BOOLEAN NOT NULL DEFAULT false,
    -- Classification results, filled by the reconcile step.
    excess_minor          TEXT,
    shortfall_minor       TEXT,
    -- The provider widget URL is single-use and short-lived; it
    -- is stored only so an idempotent create can hand back the
    -- same live URL instead of minting a second one.
    widget_url            TEXT,
    widget_expires_at     TIMESTAMPTZ,
    expires_at            TIMESTAMPTZ NOT NULL,
    created_at            TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at            TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- The watcher matches arrivals by (chain, destination, token)
-- over live sessions; the create path looks sessions up by
-- checkout. Those are the only two lookups, so those are the
-- only two indexes.
CREATE INDEX IF NOT EXISTS idx_onramp_sessions_checkout
    ON onramp_sessions(unified_checkout_id);
CREATE INDEX IF NOT EXISTS idx_onramp_sessions_watch
    ON onramp_sessions(chain_id, destination_address, token_address)
    WHERE status IN ('created', 'provider_settled');

-- At most one live session per checkout (a second create while
-- one is live returns the live one; a session in review blocks
-- a new one until a human resolves it — the double-pay guard).
CREATE UNIQUE INDEX IF NOT EXISTS idx_onramp_sessions_one_live
    ON onramp_sessions(unified_checkout_id)
    WHERE status IN ('created', 'provider_settled', 'needs_review');

CREATE TABLE IF NOT EXISTS onramp_webhook_events (
    id           UUID PRIMARY KEY,
    provider     TEXT NOT NULL,
    payload_hash TEXT NOT NULL,
    session_id   UUID REFERENCES onramp_sessions(id) ON DELETE SET NULL,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (provider, payload_hash)
);
