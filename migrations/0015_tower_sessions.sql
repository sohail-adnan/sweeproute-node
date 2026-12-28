-- Session table for tower-sessions-sqlx-store 0.15.0 PostgresStore
-- (default schema/table names), created with the store's own migrate
-- schema so the `sessions` feature works without a startup migrate
-- call. Harmless while the feature is off: an empty table, no rows.
-- Postgres is the session authority; sessions are never cached.
CREATE SCHEMA IF NOT EXISTS "tower_sessions";
CREATE TABLE IF NOT EXISTS "tower_sessions"."session" (
    id text PRIMARY KEY NOT NULL,
    data bytea NOT NULL,
    expiry_date timestamptz NOT NULL
);
