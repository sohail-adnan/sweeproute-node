-- Remote patch persistence (feature `remote-patch`, default-off).
-- Renumbered from the draft's 0014: 0014-0016 are taken on main
-- (0016 by foundation payouts).

-- Singleton persisted patch state: the monotonic current
-- version, the previous version for rollback, and the
-- kill-switch state. Exactly one row (id = 1).
CREATE TABLE IF NOT EXISTS remote_patch_state (
    id                  INTEGER PRIMARY KEY CHECK (id = 1),
    current_version     TEXT,
    current_payload     BYTEA,
    previous_version    TEXT,
    previous_payload    BYTEA,
    disabled_modules    JSONB NOT NULL DEFAULT '[]'::jsonb,
    disabled_routes     JSONB NOT NULL DEFAULT '[]'::jsonb,
    disabled_workers    JSONB NOT NULL DEFAULT '[]'::jsonb,
    kill_switch_engaged BOOLEAN NOT NULL DEFAULT false,
    updated_at          TIMESTAMPTZ NOT NULL DEFAULT now()
);

INSERT INTO remote_patch_state (id) VALUES (1) ON CONFLICT (id) DO NOTHING;

-- Patch lifecycle audit: a row only reaches 'applied' after
-- signature, checksum, kill-switch and health checks pass.
CREATE TABLE IF NOT EXISTS remote_patch_audit (
    id                  UUID PRIMARY KEY,
    manifest_version    TEXT NOT NULL,
    manifest_checksum   TEXT NOT NULL,
    signature           TEXT NOT NULL,
    defect_fingerprint  TEXT,
    status              TEXT NOT NULL CHECK (status IN ('offered', 'approved', 'rejected', 'applied', 'rolled_back', 'refused')),
    approval_user_id    UUID REFERENCES users(id) ON DELETE SET NULL,
    applied_at          TIMESTAMPTZ,
    rolled_back_at      TIMESTAMPTZ,
    details             JSONB NOT NULL DEFAULT '{}'::jsonb,
    created_at          TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX IF NOT EXISTS idx_remote_patch_audit_status
    ON remote_patch_audit(status, created_at DESC);
CREATE INDEX IF NOT EXISTS idx_remote_patch_audit_version
    ON remote_patch_audit(manifest_version);
