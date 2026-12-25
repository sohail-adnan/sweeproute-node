#!/usr/bin/env bash
set -euo pipefail

DATA_DIR="${DATA_DIR:-/data}"
PG_DATA="${DATA_DIR}/postgres"
VK_DATA="${DATA_DIR}/valkey"
PG_PASS_FILE="${DATA_DIR}/.pg_password"
SESSION_FILE="${DATA_DIR}/.session_secret"
PG_BIN="$(dirname "$(find /usr/lib/postgresql -name initdb | head -n1)")"

mkdir -p "$PG_DATA" "$VK_DATA"
# Secret provider directory: TOTP/webhook values live here (0700, app user),
# never in PostgreSQL; the database stores only secret:// references.
SECRET_DIR="${SECRET_DIR:-${DATA_DIR}/secrets}"
mkdir -p "$SECRET_DIR"
chown sweeproute:sweeproute "$SECRET_DIR"
chmod 700 "$SECRET_DIR"
export SECRET_DIR
chown -R postgres:postgres "$PG_DATA"
chmod 700 "$PG_DATA"

# Generate and persist a random PostgreSQL password on first boot (never hardcoded)
if [ ! -f "$PG_PASS_FILE" ]; then
  umask 077
  openssl rand -hex 24 > "$PG_PASS_FILE"
fi
chmod 600 "$PG_PASS_FILE"
chown root:root "$PG_PASS_FILE"
PG_PASS="$(cat "$PG_PASS_FILE")"

# Persist a random SESSION_SECRET if not explicitly provided by env
if [ -z "${SESSION_SECRET:-}" ]; then
  if [ ! -f "$SESSION_FILE" ]; then
    umask 077
    openssl rand -hex 32 > "$SESSION_FILE"
  fi
  chmod 600 "$SESSION_FILE"
  chown root:root "$SESSION_FILE"
  export SESSION_SECRET="$(cat "$SESSION_FILE")"
fi

# Initialize PostgreSQL cluster on first boot with scram-sha-256 auth
if [ ! -f "${PG_DATA}/PG_VERSION" ]; then
  su - postgres -c "${PG_BIN}/initdb -D '${PG_DATA}' --encoding=UTF8 --locale=C.UTF-8 --auth-host=scram-sha-256 --auth-local=peer"
  {
    echo "listen_addresses = '127.0.0.1'"
    echo "shared_buffers = 128MB"
    echo "max_connections = 40"
    echo "password_encryption = scram-sha-256"
  } >> "${PG_DATA}/postgresql.conf"
fi

# Upgrade any legacy trust entries on loopback to scram-sha-256
if grep -qE '^host\s+all\s+all\s+(127\.0\.0\.1/32|::1/128)\s+trust' "${PG_DATA}/pg_hba.conf"; then
  sed -i -E 's/^(host\s+all\s+all\s+(127\.0\.0\.1\/32|::1\/128)\s+)trust/\1scram-sha-256/' "${PG_DATA}/pg_hba.conf"
fi

# Ensure postgres log file stays owned by postgres:postgres inside PG_DATA
touch "${PG_DATA}/postgres.log"
chown postgres:postgres "${PG_DATA}/postgres.log"
chmod 600 "${PG_DATA}/postgres.log"

# Start PostgreSQL (bound strictly to loopback)
su - postgres -c "${PG_BIN}/pg_ctl -D '${PG_DATA}' -l '${PG_DATA}/postgres.log' start"

# Provision/sync sweeproute role password via stdin without exposing it in process args
su - postgres -c "psql -v ON_ERROR_STOP=1" <<SQL
DO \$\$
BEGIN
  IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'sweeproute') THEN
    EXECUTE format('CREATE USER sweeproute WITH PASSWORD %L', '${PG_PASS}');
  ELSE
    EXECUTE format('ALTER USER sweeproute WITH PASSWORD %L', '${PG_PASS}');
  END IF;
END
\$\$;
SQL
su - postgres -c "psql -tc \"SELECT 1 FROM pg_database WHERE datname='sweeproute'\" | grep -q 1 || psql -c \"CREATE DATABASE sweeproute OWNER sweeproute;\""

if [ -z "${DATABASE_URL:-}" ]; then
  export DATABASE_URL="postgres://sweeproute:${PG_PASS}@127.0.0.1:5432/sweeproute"
fi
unset PG_PASS

# Start Valkey (or redis-server fallback on Debian bookworm) bound strictly to loopback
CACHE_BIN="$(command -v valkey-server || command -v redis-server)"
"$CACHE_BIN" --dir "$VK_DATA" --bind 127.0.0.1 --port 6379 --daemonize yes --appendonly yes

# Graceful shutdown handler to prevent database corruption on container stop
cleanup() {
  echo "[sweeproute] shutting down gracefully..."
  if [ -n "${APP_PID:-}" ]; then
    kill -TERM "$APP_PID" 2>/dev/null || true
    wait "$APP_PID" 2>/dev/null || true
  fi
  su - postgres -c "${PG_BIN}/pg_ctl -D '${PG_DATA}' -m fast stop" || true
  pkill -TERM -f "valkey-server|redis-server" || true
}
trap cleanup SIGTERM SIGINT

# Drop privileges before launching the HTTP API & workers
setpriv --reuid=sweeproute --regid=sweeproute --init-groups /usr/local/bin/sweeproute-node &
APP_PID=$!
wait "$APP_PID"
