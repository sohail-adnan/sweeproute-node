#!/usr/bin/env bash
set -euo pipefail

DATA_DIR="${DATA_DIR:-/data}"
PG_DATA="${DATA_DIR}/postgres"
VK_DATA="${DATA_DIR}/valkey"
PG_BIN="$(dirname "$(find /usr/lib/postgresql -name initdb | head -n1)")"

mkdir -p "$PG_DATA" "$VK_DATA"
chown -R postgres:postgres "$PG_DATA"

# Initialize PostgreSQL cluster on first boot
if [ ! -f "${PG_DATA}/PG_VERSION" ]; then
  su - postgres -c "${PG_BIN}/initdb -D '${PG_DATA}' --encoding=UTF8 --locale=C.UTF-8"
  echo "host all all 127.0.0.1/32 trust" >> "${PG_DATA}/pg_hba.conf"
  echo "listen_addresses = '127.0.0.1'" >> "${PG_DATA}/postgresql.conf"
  echo "shared_buffers = 128MB" >> "${PG_DATA}/postgresql.conf"
  echo "max_connections = 40" >> "${PG_DATA}/postgresql.conf"
fi

# Start PostgreSQL
su - postgres -c "${PG_BIN}/pg_ctl -D '${PG_DATA}' -l '${DATA_DIR}/postgres.log' start"
su - postgres -c "psql -tc \"SELECT 1 FROM pg_roles WHERE rolname='sweeproute'\" | grep -q 1 || psql -c \"CREATE USER sweeproute WITH PASSWORD 'sweeproute';\""
su - postgres -c "psql -tc \"SELECT 1 FROM pg_database WHERE datname='sweeproute'\" | grep -q 1 || psql -c \"CREATE DATABASE sweeproute OWNER sweeproute;\""

# Start Valkey (or redis-server fallback on older Debian repos)
CACHE_BIN="$(command -v valkey-server || command -v redis-server)"
"$CACHE_BIN" --dir "$VK_DATA" --bind 127.0.0.1 --port 6379 --daemonize yes --appendonly yes

# Graceful shutdown handler to prevent database corruption on container stop
cleanup() {
  echo "[sweeproute] shutting down gracefully..."
  [ -n "${APP_PID:-}" ] && kill -TERM "$APP_PID" 2>/dev/null || true
  wait "${APP_PID:-}" 2>/dev/null || true
  su - postgres -c "${PG_BIN}/pg_ctl -D '${PG_DATA}' -m fast stop" || true
  pkill -TERM -f "valkey-server|redis-server" || true
}
trap cleanup SIGTERM SIGINT

/usr/local/bin/sweeproute-node &
APP_PID=$!
wait "$APP_PID"
