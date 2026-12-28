-- SWEEPROUTE Foundation Lane: Remote Patch Audit Table
-- Tracks all patch lifecycle events (offered, approved, applied, rolled back)
-- with full fingerprint and defect tracking

CREATE TABLE IF NOT EXISTS remote_patch_audit (
    id                          BIGSERIAL PRIMARY KEY,
    manifest_version            TEXT NOT NULL,
    manifest_checksum           TEXT NOT NULL,
    signature_fingerprint       TEXT NOT NULL,
    defect_fingerprint          TEXT,
    status                      TEXT NOT NULL CHECK (status IN ('offered', 'approved', 'rejected', 'applied', 'rolled_back', 'refused')),
    refusal_reason              TEXT,
    severity                    TEXT CHECK (severity IN ('critical', 'high', 'medium', 'low')),
    auto_approved               BOOLEAN NOT NULL DEFAULT false,
    policy_id                   TEXT,
    approval_user_id            UUID REFERENCES users(id) ON DELETE SET NULL,
    applied_at                  TIMESTAMPTZ,
    rolled_back_at              TIMESTAMPTZ,
    health_check_before         JSONB,
    health_check_after          JSONB,
    details                     JSONB NOT NULL DEFAULT '{}'::jsonb,
    created_at                  TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX IF NOT EXISTS idx_remote_patch_audit_status ON remote_patch_audit(status, created_at DESC);
CREATE INDEX IF NOT EXISTS idx_remote_patch_audit_version ON remote_patch_audit(manifest_version);
CREATE INDEX IF NOT EXISTS idx_remote_patch_audit_approval ON remote_patch_audit(approval_user_id, created_at DESC);

-- Pre-approved policy table for automatic security patches
CREATE TABLE IF NOT EXISTS remote_patch_policy (
    id                          TEXT PRIMARY KEY,
    operator_id                 TEXT NOT NULL,
    min_severity                TEXT NOT NULL CHECK (min_severity IN ('critical', 'high', 'medium', 'low')),
    max_version_jump            INTEGER NOT NULL DEFAULT 1,
    approval_window_hours       INTEGER NOT NULL DEFAULT 72,
    enabled                     BOOLEAN NOT NULL DEFAULT true,
    created_at                  TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at                  TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX IF NOT EXISTS idx_remote_patch_policy_enabled ON remote_patch_policy(enabled, operator_id);
