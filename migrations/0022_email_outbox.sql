-- Email outbox (feature `email-outbox`, default-off): the queue
-- the email job drains.
--
-- Database-lean justification (named queries only):
-- - ONE table is needed because the job machinery (apalis) owns
--   job scheduling/retry, not business rows: a producer first
--   records WHAT must be emailed (template + recipient +
--   parameters) and the SendEmailOutbox job reads pending rows,
--   sends them, and marks the outcome on the same row. Without
--   this table there is nowhere durable for a payment-received
--   or allowance-low email to wait out an SMTP outage.
-- - Columns are exactly what the drain query and the two
--   templates need: template name, recipient, JSON parameters,
--   status, attempt count, a sanitised error category (never a
--   provider response, never a credential) and timestamps.
-- - The single index serves the drain query
--   (status = 'pending' ORDER BY created_at) and nothing else.
-- No provider configuration lives here: the provider is ONE
-- secret:// reference in the central config, resolved through
-- the secret manager at startup.

CREATE TABLE IF NOT EXISTS email_outbox (
    id          UUID PRIMARY KEY,
    template    TEXT NOT NULL CHECK (template IN ('payment_received', 'allowance_low')),
    recipient   TEXT NOT NULL,
    params      JSONB NOT NULL DEFAULT '{}'::jsonb,
    status      TEXT NOT NULL DEFAULT 'pending' CHECK (status IN ('pending', 'sent')),
    attempts    INTEGER NOT NULL DEFAULT 0,
    last_error  TEXT,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    sent_at     TIMESTAMPTZ
);

CREATE INDEX IF NOT EXISTS idx_email_outbox_pending
    ON email_outbox(status, created_at);
