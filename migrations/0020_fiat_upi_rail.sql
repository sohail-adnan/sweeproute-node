-- MVP2 native fiat rails, UPI first (feature `fiat`, default-off):
-- operator rail accounts and fiat invoices.
--
-- The operator is the custodian of fiat under its own local law;
-- these tables hold no bank credentials and no secret values. A
-- rail account records the operator's own UPI virtual payment
-- address (VPA) and its verification state. Verification in this
-- packet is an operator attestation recorded with actor and time;
-- it is labelled `operator_attestation` in the row itself so no
-- reader can mistake it for an automated bank proof.

CREATE TABLE IF NOT EXISTS fiat_rail_accounts (
    id                  UUID PRIMARY KEY,
    tenant_id           UUID NOT NULL REFERENCES tenants(id) ON DELETE CASCADE,
    -- NULL: the operator's own rail account. Set: a merchant's
    -- rail account, owned by that project; the merchant manages
    -- it inside his own project scope and the money lands in
    -- the merchant's own bank account.
    project_id          UUID REFERENCES projects(id) ON DELETE CASCADE,
    rail                TEXT NOT NULL CHECK (rail IN ('upi')),
    vpa                 TEXT NOT NULL,
    payee_name          TEXT NOT NULL,
    verification_status TEXT NOT NULL DEFAULT 'unverified'
                        CHECK (verification_status IN ('unverified', 'verified')),
    verification_method TEXT,
    verified_by         TEXT,
    verified_at         TIMESTAMPTZ,
    created_at          TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at          TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (tenant_id, rail, vpa)
);

CREATE INDEX IF NOT EXISTS idx_fiat_rail_accounts_tenant
    ON fiat_rail_accounts(tenant_id);

-- One fiat invoice: a collection request against one rail account.
-- `amount_usd_micros` is the operator-declared USD value of the
-- invoice at creation time (the platform's fee terms are USD
-- denominated); it is a declared value, not a market FX quote.
-- `txn_ref` is the unique UPI transaction reference (`tr`) carried
-- in the payment payload.
--
-- Status vocabulary is deliberately honest: a payer-submitted UTR
-- moves an invoice to `utr_reported`, which means "the payer says
-- they paid" and nothing more. The only confirmed state is
-- `operator_confirmed`, reached by an operator action recorded
-- with actor, time and method. There is no auto-verified state.
CREATE TABLE IF NOT EXISTS fiat_invoices (
    id                  UUID PRIMARY KEY,
    tenant_id           UUID NOT NULL REFERENCES tenants(id) ON DELETE CASCADE,
    -- Copied from the rail account at creation: NULL for the
    -- operator's own invoices, the merchant's project for a
    -- merchant invoice. The fee-wallet deduction for a
    -- confirmed invoice names this merchant (project).
    project_id          UUID REFERENCES projects(id) ON DELETE CASCADE,
    rail_account_id     UUID NOT NULL REFERENCES fiat_rail_accounts(id) ON DELETE CASCADE,
    external_ref        TEXT NOT NULL,
    amount_fiat_minor   BIGINT NOT NULL CHECK (amount_fiat_minor > 0),
    currency            TEXT NOT NULL DEFAULT 'INR',
    amount_usd_micros   BIGINT NOT NULL CHECK (amount_usd_micros > 0),
    txn_ref             TEXT NOT NULL,
    status              TEXT NOT NULL DEFAULT 'awaiting_payment'
                        CHECK (status IN ('awaiting_payment', 'utr_reported',
                                          'operator_confirmed', 'cancelled')),
    payer_utr           TEXT,
    utr_reported_at     TIMESTAMPTZ,
    confirmation_method TEXT,
    confirmed_by        TEXT,
    confirmed_at        TIMESTAMPTZ,
    created_at          TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at          TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (tenant_id, external_ref),
    UNIQUE (txn_ref)
);

CREATE INDEX IF NOT EXISTS idx_fiat_invoices_tenant
    ON fiat_invoices(tenant_id, created_at DESC);
