#!/usr/bin/env bash
set -euo pipefail

# Shutdown supervision (validation, drain, exit-code propagation) lives in
# supervision.sh so tests execute the real logic. Validate the drain/stop
# budget before any side effect: a bad env value fails closed at startup,
# not halfway through a container stop.
ENTRYPOINT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
if [ -f "${ENTRYPOINT_DIR}/supervision.sh" ]; then
  # shellcheck source=docker/supervision.sh
  . "${ENTRYPOINT_DIR}/supervision.sh"
elif [ -f "${ENTRYPOINT_DIR}/sweeproute-supervision.sh" ]; then
  # shellcheck source=/dev/null
  . "${ENTRYPOINT_DIR}/sweeproute-supervision.sh"
else
  echo "[sweeproute] supervision.sh not found next to entrypoint (fail-closed)" >&2
  exit 1
fi
validate_shutdown_budget

DATA_DIR="${DATA_DIR:-/data}"
PG_DATA="${DATA_DIR}/postgres"
PG_PASS_FILE="${DATA_DIR}/.pg_password"
SESSION_FILE="${DATA_DIR}/.session_secret"
PG_BIN="$(dirname "$(find /usr/lib/postgresql -name initdb | head -n1)")"

mkdir -p "$PG_DATA"
# Secret provider directory: TOTP/webhook values live here (0700, app user),
# never in PostgreSQL; the database stores only secret:// references.
SECRET_DIR="${SECRET_DIR:-${DATA_DIR}/secrets}"
# Never follow a planted symlink for the secret directory or key files.
if [ -L "$SECRET_DIR" ]; then echo "SECRET_DIR is a symlink (fail-closed)" >&2; exit 1; fi
mkdir -p "$SECRET_DIR"
chown sweeproute:sweeproute "$SECRET_DIR"
chmod 700 "$SECRET_DIR"
export SECRET_DIR
# Encrypted secret provider master key: generated once, kept OUTSIDE the
# secret directory so a copy of that directory alone decrypts nothing.
# The app runs as sweeproute, so the key file is 0600 for that user only.
# Operators may instead supply SECRET_MASTER_KEY_FILE or SECRET_MASTER_KEY.
if [ -z "${SECRET_MASTER_KEY_FILE:-}" ] && [ -z "${SECRET_MASTER_KEY:-}" ]; then
  MASTER_KEY_FILE="${DATA_DIR}/.secret_master_key"
  if [ -L "$MASTER_KEY_FILE" ]; then echo "master key file is a symlink (fail-closed)" >&2; exit 1; fi
  if [ ! -f "$MASTER_KEY_FILE" ]; then
    umask 077
    openssl rand -hex 32 > "$MASTER_KEY_FILE"
  fi
  chmod 600 "$MASTER_KEY_FILE"
  chown sweeproute:sweeproute "$MASTER_KEY_FILE"
  export SECRET_MASTER_KEY_FILE="$MASTER_KEY_FILE"
fi
chown -R postgres:postgres "$PG_DATA"
chmod 700 "$PG_DATA"

# Generate and persist a random PostgreSQL password on first boot (never hardcoded)
if [ -L "$PG_PASS_FILE" ]; then echo "PG_PASS_FILE is a symlink (fail-closed)" >&2; exit 1; fi
if [ ! -f "$PG_PASS_FILE" ]; then
  umask 077
  openssl rand -hex 24 > "$PG_PASS_FILE"
fi
chmod 600 "$PG_PASS_FILE"
chown root:root "$PG_PASS_FILE"
PG_PASS="$(cat "$PG_PASS_FILE")"

# Persist a random SESSION_SECRET if not explicitly provided by env
if [ -z "${SESSION_SECRET:-}" ]; then
  if [ -L "$SESSION_FILE" ]; then echo "SESSION_FILE is a symlink (fail-closed)" >&2; exit 1; fi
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

# Force JIT off at every boot: the image ships without the
# LLVM libraries PostgreSQL's JIT plugin needs (removed in
# the Dockerfile), so no data volume, old or new, may run
# with JIT enabled.
if grep -qE '^[[:space:]]*jit[[:space:]]*=' "${PG_DATA}/postgresql.conf"; then
  sed -i -E 's/^[[:space:]]*jit[[:space:]]*=.*/jit = off/' "${PG_DATA}/postgresql.conf"
else
  echo "jit = off" >> "${PG_DATA}/postgresql.conf"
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

# Graceful shutdown: tini (PID 1) forwards SIGTERM/SIGINT to this script;
# supervise (supervision.sh) drains the node first, then stop_postgres
# fast-stops embedded PostgreSQL. The computed budget
# (NODE_DRAIN_SECS + PG_STOP_SECS, default 20 + 5 = 25s) is validated
# above to stay below the compose stop_grace_period of 30s, and the
# entrypoint exit code is the node's real exit code: 0 after a graceful
# drain, the crash code after a crash, 137 only if the drain timed out
# and the node had to be SIGKILLed.
stop_postgres() {
  timeout "${PG_STOP_SECS}" su - postgres -c "${PG_BIN}/pg_ctl -D '${PG_DATA}' -m fast stop" || true
}

# Drop privileges before launching the HTTP API & workers. supervise runs
# setpriv -> sweeproute-node directly in the background (no intermediate
# shell on the node exec path); this entrypoint shell stays only as
# shutdown supervisor so embedded PostgreSQL is fast-stopped after the
# node drains.
NODE_EXIT_CODE=0
supervise setpriv --reuid=sweeproute --regid=sweeproute --init-groups /usr/local/bin/sweeproute-node || NODE_EXIT_CODE=$?
exit "$NODE_EXIT_CODE"
