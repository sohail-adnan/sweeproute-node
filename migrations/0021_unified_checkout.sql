-- Unified checkout (feature `fiat`, default-off): ONE checkout
-- record that links ONE existing crypto payment and ONE fiat
-- invoice for the same order, so a customer can pay either rail
-- and close the same invoice exactly once.
--
-- Database-lean justification (named queries only):
-- - `unified_checkouts` is the single row the public checkout
--   page reads (by id) and the close path updates (by id, and by
--   payment_id / fiat_invoice_id from the two completion hooks).
--   The three unique constraints are the indexes those lookups
--   use; no other index is added.
-- - `unified_checkout_duplicates` holds one row per duplicate
--   completion attempt (the second rail finishing after the
--   first closed the checkout). The close path must record it
--   without a second close or second webhook; a counter column
--   alone could not say which rail or when, which the operator
--   needs to reconcile a double-paying customer.
-- No amounts are copied here: the crypto amount stays on
-- `payments`, the fiat amount stays on `fiat_invoices`; this
-- table holds links and close state only.

CREATE TABLE IF NOT EXISTS unified_checkouts (
    id               UUID PRIMARY KEY,
    tenant_id        UUID NOT NULL REFERENCES tenants(id) ON DELETE CASCADE,
    project_id       UUID NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    payment_id       UUID NOT NULL UNIQUE REFERENCES payments(id) ON DELETE CASCADE,
    fiat_invoice_id  UUID NOT NULL UNIQUE REFERENCES fiat_invoices(id) ON DELETE CASCADE,
    status           TEXT NOT NULL DEFAULT 'open'
                     CHECK (status IN ('open', 'closed')),
    closed_via       TEXT CHECK (closed_via IN ('crypto', 'fiat')),
    closed_by        TEXT,
    closed_at        TIMESTAMPTZ,
    created_at       TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at       TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE IF NOT EXISTS unified_checkout_duplicates (
    id                  UUID PRIMARY KEY,
    unified_checkout_id UUID NOT NULL REFERENCES unified_checkouts(id) ON DELETE CASCADE,
    via                 TEXT NOT NULL CHECK (via IN ('crypto', 'fiat')),
    actor               TEXT NOT NULL,
    created_at          TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX IF NOT EXISTS idx_unified_checkout_duplicates_parent
    ON unified_checkout_duplicates(unified_checkout_id);
