-- Issuer blacklist monitoring (feature `blacklist-monitor`,
-- CONTRACTS C33). Two tables, each with a named job:
--
-- `blacklist_states` is the durable per-target blacklist state
-- for the pinned stablecoins. It exists because transition-only
-- alerting and auditing must survive restarts (an in-memory flag
-- would re-alert, or silently miss a clearing, on every restart),
-- because the status view reads it, and because the invoice
-- creation pause check needs the party attribution recorded with
-- the state. No existing table holds per-address issuer
-- blacklist state: `chain_sync_state` is per-chain sync cursors
-- and `deposit_events` records transfers, not issuer lists.
-- One row per (chain, token, address); `target_kind` is one of
-- factory / platform_collector / operator_collector /
-- merchant_recipient / deposit. Tenant and project are NULL for
-- platform targets (factory, platform collector).
CREATE TABLE IF NOT EXISTS blacklist_states (
    chain_id BIGINT NOT NULL,
    token_address TEXT NOT NULL,
    address TEXT NOT NULL,
    target_kind TEXT NOT NULL,
    tenant_id UUID,
    project_id UUID,
    blacklisted BOOLEAN NOT NULL DEFAULT FALSE,
    first_detected_block BIGINT,
    first_detected_tx TEXT,
    last_checked_block BIGINT NOT NULL DEFAULT 0,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (chain_id, token_address, address)
);

-- `blacklist_pauses` is the per-party new-invoice pause set by a
-- blacklist detection (by the monitor itself when the auto-pause
-- switch is on, or by the operator's one-step action on the
-- alert). It exists because invoice creation must consult the
-- pause without recomputing blacklist state, and because the
-- source matters: a monitor-set pause clears automatically when
-- the address leaves the blacklist, an operator-set pause is
-- lifted only by the operator. `scope_kind` is one of platform
-- (scope_id is the zero UUID: every party on the chain), tenant
-- (scope_id is the tenant id) or project (scope_id is the
-- project id). A pause never touches existing deposits or
-- sweeps; it refuses NEW invoice creation only, exactly like
-- the C29 licence gate.
CREATE TABLE IF NOT EXISTS blacklist_pauses (
    chain_id BIGINT NOT NULL,
    scope_kind TEXT NOT NULL,
    scope_id UUID NOT NULL,
    source TEXT NOT NULL,
    reason TEXT NOT NULL DEFAULT '',
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (chain_id, scope_kind, scope_id)
);

CREATE INDEX IF NOT EXISTS idx_blacklist_pauses_scope
    ON blacklist_pauses (scope_kind, scope_id);
