-- Password reset tokens (story U1: the forgot-password flow on the
-- one standard session system, the custom HMAC access token plus
-- rotating refresh family in src/api/session.rs).
--
-- Why: the node had no self-service password reset at all — the
-- login page told operators to ask the node owner for help. U1 adds
-- request + complete reset routes. A reset token is a bearer secret,
-- so only its SHA-256 hash is stored (the same hash-only rule the
-- refresh tokens follow in migration 0008); the raw token travels
-- once, inside the reset email queued through the email outbox, and
-- is never logged or written anywhere else.
--
-- Shape: one row per issued token. Issuing a new token marks every
-- earlier unused token for the same user used, so only the newest
-- link works. Completion is a single atomic UPDATE that claims the
-- row (used_at) only while it is unused and unexpired, so a replayed
-- or raced token loses. The 60-minute expiry is set by the issuing
-- handler, stored verbatim as timestamptz like the refresh tables.

CREATE TABLE IF NOT EXISTS password_reset_tokens (
    id UUID PRIMARY KEY,
    tenant_id UUID NOT NULL,
    user_id UUID NOT NULL,
    token_hash TEXT NOT NULL,
    expires_at TIMESTAMPTZ NOT NULL,
    used_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX IF NOT EXISTS idx_password_reset_tokens_hash
    ON password_reset_tokens (token_hash);
CREATE INDEX IF NOT EXISTS idx_password_reset_tokens_user
    ON password_reset_tokens (user_id);

-- The reset email is a new outbox template: migration 0022 pinned
-- email_outbox.template to the two templates that existed then, so
-- the check is widened here to name the third. The renderer for it
-- lives with the other templates in src/email_outbox.rs.
ALTER TABLE email_outbox
    DROP CONSTRAINT IF EXISTS email_outbox_template_check;
ALTER TABLE email_outbox
    ADD CONSTRAINT email_outbox_template_check
    CHECK (template IN ('payment_received', 'allowance_low', 'password_reset'));
