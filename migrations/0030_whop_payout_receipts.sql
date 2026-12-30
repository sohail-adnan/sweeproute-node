-- Whop payout receipts (feature fiat-whop, CONTRACTS C44;
-- the C39 addendum). When Whop pays a merchant's balance out
-- in crypto to the platform wallet SweepRoute provisioned for
-- his project, the node's Base watcher already observes the
-- inbound USDC transfer; this table records it as a payout
-- receipt against the merchant's Whop connection.
--
-- A receipt is informational money truth ONLY: it never
-- confirms an invoice, never closes a checkout and is never
-- reconciled against individual invoices (a payout is a
-- batched balance withdrawal, net of Whop's fee and any
-- reserve). Invoice truth stays with the verified
-- payment.succeeded webhook (C39.E6).
--
-- Justification for the new table: no existing table records
-- watcher-observed transfers against a fiat-gateway
-- connection; whop_ledger_events is session-keyed and a
-- payout belongs to no session. The (tx_hash, log_index)
-- unique pair is the dedupe anchor: a watcher rescan
-- re-reporting the same transfer inserts nothing.
--
-- The addendum draft used BIGINT identity ids; the merged
-- codebase's convention (migration 0028 and every table it
-- touches) is UUID primary keys generated in Rust, and
-- whop_connections.id is a UUID, so the foreign key requires
-- UUID here too.

CREATE TABLE IF NOT EXISTS whop_payout_receipts (
    id UUID PRIMARY KEY,
    connection_id UUID NOT NULL REFERENCES whop_connections(id),
    project_id UUID NOT NULL REFERENCES projects(id),
    tenant_id UUID NOT NULL REFERENCES tenants(id),
    tx_hash TEXT NOT NULL,
    log_index INTEGER NOT NULL,
    -- USDC, 6dp minor units, exactly as observed on-chain.
    amount_minor BIGINT NOT NULL,
    asset TEXT NOT NULL DEFAULT 'USDC',
    network TEXT NOT NULL DEFAULT 'Base',
    from_address TEXT NOT NULL,
    to_address TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (tx_hash, log_index)
);

-- Merchant/operator receipt lists: receipts by connection,
-- newest first.
CREATE INDEX IF NOT EXISTS whop_payout_receipts_by_connection
    ON whop_payout_receipts (connection_id, created_at DESC);
