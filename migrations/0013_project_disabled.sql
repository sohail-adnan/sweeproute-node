-- Safe merchant removal (2026-12-27): removing a merchant disables the
-- project. Rows are never deleted, so unpaid and paid deposits keep
-- their records and old paid deposits still sweep.
ALTER TABLE projects ADD COLUMN IF NOT EXISTS disabled_at TIMESTAMPTZ;
