-- SweepRoute Node — Secrets out of the database (issues #80, #49, #50; CONTRACTS.md C13)
--
-- Expand step: add secret:// reference + SHA-256 fingerprint columns.
-- The application startup migration moves legacy sealed values
-- (users.totp_secret_hex, projects.webhook_secret) into the file secret
-- provider, verifies read-back by fingerprint, then wipes those cells.
-- New writes bind only the reference and fingerprint.
-- Contract step (follow-up migration after one release on references):
-- DROP the legacy value columns. They are intentionally not dropped here:
-- sqlx runs all migrations before application code, so dropping now would
-- destroy sealed values before they can be moved to the provider.

ALTER TABLE users
    ADD COLUMN IF NOT EXISTS totp_secret_ref TEXT
        CHECK (totp_secret_ref IS NULL OR totp_secret_ref LIKE 'secret://file/%'),
    ADD COLUMN IF NOT EXISTS totp_secret_fingerprint TEXT;

ALTER TABLE projects
    ADD COLUMN IF NOT EXISTS webhook_secret_ref TEXT
        CHECK (webhook_secret_ref IS NULL OR webhook_secret_ref LIKE 'secret://file/%'),
    ADD COLUMN IF NOT EXISTS webhook_secret_fingerprint TEXT;

-- Legacy value columns must never hold a reference-shaped or new value again;
-- they are wiped by the startup migration and dropped in the follow-up.
COMMENT ON COLUMN users.totp_secret_hex IS 'LEGACY sealed value, wiped at startup after move to secret provider; drop in follow-up migration';
COMMENT ON COLUMN projects.webhook_secret IS 'LEGACY sealed value, wiped at startup after move to secret provider; drop in follow-up migration';

-- New project rows no longer write the legacy column at all.
ALTER TABLE projects ALTER COLUMN webhook_secret DROP NOT NULL;
ALTER TABLE projects ALTER COLUMN webhook_secret SET DEFAULT '';
