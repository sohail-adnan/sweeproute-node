-- SweepRoute Node — P0-5: webhook lease, dead-letter visibility, event dedupe
-- (cloud issue sohail-adnan/sweeproute-cloud#3, node half)

-- A claimed delivery is leased to one worker (token + expiry). Only the
-- current lease holder may record the result, so a slow/stale worker cannot
-- overwrite a delivered or dead-lettered row after another worker reclaims it.
ALTER TABLE webhook_deliveries
    ADD COLUMN IF NOT EXISTS lease_token UUID,
    ADD COLUMN IF NOT EXISTS lease_expires_at TIMESTAMPTZ,
    ADD COLUMN IF NOT EXISTS dead_lettered_at TIMESTAMPTZ,
    ADD COLUMN IF NOT EXISTS dedupe_key TEXT;

-- One logical event per dedupe key (e.g. one sweep.confirmed per project+batch).
CREATE UNIQUE INDEX IF NOT EXISTS idx_webhooks_dedupe_key
    ON webhook_deliveries (dedupe_key)
    WHERE dedupe_key IS NOT NULL;

CREATE INDEX IF NOT EXISTS idx_webhooks_claimable
    ON webhook_deliveries (status, next_retry_at, lease_expires_at);
