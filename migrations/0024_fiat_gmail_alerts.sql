-- Gmail bank-alert channel (feature `fiat-gmail`): one row
-- per Gmail message the poller has judged, verified or
-- rejected.
--
-- Why this table exists (a recorded deviation from the
-- design's "no other new tables" line): the design requires
-- rejected alerts to be recorded with their reason, the
-- operator to see a rejected-alert count, the merchant to
-- see unmatched alerts, and a message to never be matched
-- twice. None of that is possible without an alerts store;
-- the confirmation/evidence row only exists once a match
-- confirms. This table is that store. The Gmail message id
-- is UNIQUE, which is the idempotency anchor.
--
-- No mail content is stored: no body, no subject, no raw
-- headers. Only the extracted match fields (amount, currency,
-- payer name, payment reference), the authentication verdict
-- facts (sender, DKIM domain, SPF/DKIM results) and the
-- outcome survive a poll.

CREATE TABLE IF NOT EXISTS fiat_mail_alerts (
    id              UUID PRIMARY KEY,
    connection_id   UUID NOT NULL REFERENCES fiat_mail_connections(id) ON DELETE CASCADE,
    gmail_message_id TEXT NOT NULL UNIQUE,
    sender          TEXT NOT NULL,
    dkim_domain     TEXT,
    spf_result      TEXT,
    dkim_result     TEXT,
    -- verified: passed the trust gate. rejected: failed it;
    -- reject_reason says which check refused it.
    verdict         TEXT NOT NULL CHECK (verdict IN ('verified', 'rejected')),
    reject_reason   TEXT,
    amount_minor    BIGINT,
    currency        TEXT,
    payer_name      TEXT,
    payment_ref     TEXT,
    -- unmatched: verified, no invoice matched yet (packet G3
    -- transitions these). matched: fed a confirmation.
    -- review: partial evidence, a human decides. rejected:
    -- verdict rejected, never matchable.
    outcome         TEXT NOT NULL DEFAULT 'unmatched'
                    CHECK (outcome IN ('matched', 'unmatched', 'review', 'rejected')),
    invoice_id      UUID REFERENCES fiat_invoices(id) ON DELETE SET NULL,
    received_at     TIMESTAMPTZ,
    created_at      TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX IF NOT EXISTS idx_fiat_mail_alerts_connection
    ON fiat_mail_alerts(connection_id, created_at DESC);
