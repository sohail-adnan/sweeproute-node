-- SweepRoute Node — Stage 4: Chain Watcher, SmartSweep Batching & Webhook Worker

CREATE TABLE IF NOT EXISTS chain_sync_state (
    chain_id              BIGINT PRIMARY KEY,
    last_processed_block  BIGINT NOT NULL DEFAULT 0,
    last_error            TEXT,
    updated_at            TIMESTAMPTZ NOT NULL DEFAULT now()
);

ALTER TABLE sweep_settings
    ADD COLUMN IF NOT EXISTS last_swept_at TIMESTAMPTZ;

ALTER TABLE payments
    ADD COLUMN IF NOT EXISTS confirmations INTEGER NOT NULL DEFAULT 0,
    ADD COLUMN IF NOT EXISTS swept_at TIMESTAMPTZ,
    ADD COLUMN IF NOT EXISTS sweep_batch_id UUID REFERENCES sweep_batches(id) ON DELETE SET NULL;

ALTER TABLE sweep_batches
    ADD COLUMN IF NOT EXISTS factory_address TEXT,
    ADD COLUMN IF NOT EXISTS calldata TEXT,
    ADD COLUMN IF NOT EXISTS total_gross TEXT NOT NULL DEFAULT '0',
    ADD COLUMN IF NOT EXISTS trigger_mode TEXT NOT NULL DEFAULT 'auto' CHECK (trigger_mode IN ('auto', 'manual')),
    ADD COLUMN IF NOT EXISTS last_error TEXT,
    ADD COLUMN IF NOT EXISTS updated_at TIMESTAMPTZ NOT NULL DEFAULT now();

CREATE TABLE IF NOT EXISTS sweep_items (
    id                  UUID PRIMARY KEY,
    batch_id            UUID NOT NULL REFERENCES sweep_batches(id) ON DELETE CASCADE,
    payment_id          UUID NOT NULL REFERENCES payments(id) ON DELETE CASCADE,
    deposit_address_id  UUID NOT NULL REFERENCES deposit_addresses(id) ON DELETE CASCADE,
    chain_id            BIGINT NOT NULL,
    token_address       TEXT NOT NULL,
    gross_amount        TEXT NOT NULL,
    status              TEXT NOT NULL DEFAULT 'queued' CHECK (status IN ('queued', 'swept', 'skipped', 'failed')),
    created_at          TIMESTAMPTZ NOT NULL DEFAULT now()
);

ALTER TABLE webhook_deliveries
    ADD COLUMN IF NOT EXISTS last_http_status INTEGER,
    ADD COLUMN IF NOT EXISTS last_error TEXT,
    ADD COLUMN IF NOT EXISTS delivered_at TIMESTAMPTZ,
    ADD COLUMN IF NOT EXISTS updated_at TIMESTAMPTZ NOT NULL DEFAULT now();

CREATE INDEX IF NOT EXISTS idx_payments_status_chain ON payments(status, chain_id);
CREATE INDEX IF NOT EXISTS idx_webhooks_pending ON webhook_deliveries(status, next_retry_at);
