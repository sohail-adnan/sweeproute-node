-- Gmail bank-alert channel (feature `fiat-gmail`), per-merchant
-- connections fix (packet: Gmail per merchant, clause C41):
-- the alert idempotency anchor moves from the Gmail message id
-- alone to (connection, message id).
--
-- Why: a Gmail message id is unique only inside its own
-- mailbox. Migration 0023 made connections per (tenant,
-- project), so one node now polls many mailboxes, and two
-- mailboxes can carry the same message id for different mail.
-- With the 0024 table's global UNIQUE on gmail_message_id, the
-- second mailbox's alert was silently dropped as "already
-- recorded": it was never judged into that connection's own
-- rows and could never match that merchant's invoices. The
-- anchor is now per connection, which is also the poller's
-- real replay boundary (a re-polled message in the SAME
-- mailbox still records nothing twice).

DO $$
DECLARE
    target_name text;
BEGIN
    SELECT con.conname INTO target_name
    FROM pg_constraint con
    JOIN pg_class rel ON rel.oid = con.conrelid
    JOIN pg_attribute att ON att.attrelid = con.conrelid
        AND att.attnum = ANY (con.conkey)
    WHERE rel.relname = 'fiat_mail_alerts'
      AND con.contype = 'u'
    GROUP BY con.conname, con.conkey
    HAVING array_length(con.conkey, 1) = 1
       AND max(att.attname) = 'gmail_message_id';
    IF target_name IS NOT NULL THEN
        EXECUTE format('ALTER TABLE fiat_mail_alerts DROP CONSTRAINT %I', target_name);
    END IF;
END $$;

CREATE UNIQUE INDEX IF NOT EXISTS idx_fiat_mail_alerts_connection_message
    ON fiat_mail_alerts (connection_id, gmail_message_id);
