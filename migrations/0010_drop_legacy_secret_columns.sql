-- SweepRoute Node — drop legacy secret value columns (C13 contract step).
--
-- Verify-then-drop: if any legacy sealed value is still present, this
-- migration fails closed and destroys nothing. The operator must first
-- run the previous release, whose startup migration moves those values
-- into the secret provider, verifies read-back by fingerprint and wipes
-- the cells; only then will this migration drop the columns. sqlx runs
-- migrations before application code, so an unconditional DROP here
-- would silently destroy unmigrated TOTP/webhook secrets.

DO $$
BEGIN
    IF EXISTS (SELECT 1 FROM users
               WHERE totp_secret_hex IS NOT NULL AND totp_secret_hex <> '') THEN
        RAISE EXCEPTION 'legacy users.totp_secret_hex values remain: run the previous release first so startup migration moves them to the secret provider';
    END IF;
    IF EXISTS (SELECT 1 FROM projects
               WHERE webhook_secret IS NOT NULL AND webhook_secret <> '') THEN
        RAISE EXCEPTION 'legacy projects.webhook_secret values remain: run the previous release first so startup migration moves them to the secret provider';
    END IF;
END $$;

ALTER TABLE users DROP COLUMN IF EXISTS totp_secret_hex;
ALTER TABLE projects DROP COLUMN IF EXISTS webhook_secret;
