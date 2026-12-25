-- P0-2: Idempotent sweep submission, submission_unknown state, and stuck-batch timestamps.
ALTER TABLE sweep_batches
    ADD COLUMN IF NOT EXISTS idempotency_key TEXT,
    ADD COLUMN IF NOT EXISTS submission_attempted_at TIMESTAMPTZ,
    ADD COLUMN IF NOT EXISTS last_alert_at TIMESTAMPTZ;

CREATE UNIQUE INDEX IF NOT EXISTS uq_sweep_batches_idempotency_key
    ON sweep_batches (idempotency_key)
    WHERE idempotency_key IS NOT NULL;

ALTER TABLE sweep_batches DROP CONSTRAINT IF EXISTS sweep_batches_status_check;
ALTER TABLE sweep_batches
    ADD CONSTRAINT sweep_batches_status_check
    CHECK (status IN ('queued', 'submitted', 'submission_unknown', 'confirmed', 'failed'));
