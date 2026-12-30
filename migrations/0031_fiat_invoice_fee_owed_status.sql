-- Hard fee rule on every fiat confirmation path (clause
-- C45): the fiat invoice status vocabulary gains `fee_owed`.
--
-- Why: migration 0020 pinned the fiat_invoices status column
-- to a CHECK list written before the fee gate existed
-- ('awaiting_payment', 'utr_reported', 'operator_confirmed',
-- 'cancelled'). Under the hard fee rule, an invoice whose
-- payment arrived but whose platform fee pull could not be
-- recorded parks in the explicit `fee_owed` status until the
-- pull succeeds; without this widening the parking UPDATE
-- violates the 0020 CHECK and the confirm path answers 500.
-- The widening is additive: every previously valid status
-- stays valid, no row changes meaning, and a rollback that
-- leaves the widened CHECK in place is harmless (the extra
-- value is simply never written by older code).

DO $$
DECLARE
    target_name text;
BEGIN
    SELECT con.conname INTO target_name
    FROM pg_constraint con
    JOIN pg_class rel ON rel.oid = con.conrelid
    JOIN pg_attribute att ON att.attrelid = con.conrelid
        AND att.attnum = ANY (con.conkey)
    WHERE rel.relname = 'fiat_invoices'
      AND con.contype = 'c'
    GROUP BY con.conname, con.conkey
    HAVING array_length(con.conkey, 1) = 1
       AND max(att.attname) = 'status';
    IF target_name IS NOT NULL THEN
        EXECUTE format('ALTER TABLE fiat_invoices DROP CONSTRAINT %I', target_name);
    END IF;
END $$;

ALTER TABLE fiat_invoices
    ADD CONSTRAINT fiat_invoices_status_check
    CHECK (status IN ('awaiting_payment', 'utr_reported',
                      'operator_confirmed', 'cancelled', 'fee_owed'));
