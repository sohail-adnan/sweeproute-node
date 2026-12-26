#!/usr/bin/env bash
set -euo pipefail

# C24: guarded restore. Live database restore is destructive, so it needs
# an explicit confirm and first takes a pre-restore snapshot; a corrupt
# archive is rejected before anything is touched.
#   SWEEPROUTE_RESTORE_CONFIRM=restore docker exec -e SWEEPROUTE_RESTORE_CONFIRM \
#     sweeproute-node /usr/local/bin/sweeproute-restore.sh /data/backups/file.sql.gz
# Drill into a scratch database (no confirm, no snapshot, created if absent):
#   docker exec -e SWEEPROUTE_RESTORE_DB=sweeproute_drill sweeproute-node \
#     /usr/local/bin/sweeproute-restore.sh /data/backups/file.sql.gz
SRC="${1:--}"
TARGET_DB="${SWEEPROUTE_RESTORE_DB:-sweeproute}"
case "$TARGET_DB" in (*[!a-z0-9_]*|'') echo "invalid SWEEPROUTE_RESTORE_DB" >&2; exit 1;; esac
log() { printf '{"event":"restore","result":"%s","target":"%s"}\n' "$1" "$TARGET_DB"; }

if [ "$SRC" != "-" ] && [ ! -f "$SRC" ]; then
  echo "backup file not found: $SRC" >&2; exit 1
fi
if [ "$SRC" != "-" ]; then
  gzip -t "$SRC"
  if [ -f "$SRC.sha256" ] && command -v sha256sum >/dev/null 2>&1; then
    (cd "$(dirname "$SRC")" && sha256sum -c "$(basename "$SRC").sha256" >/dev/null)
  fi
fi

if [ "$TARGET_DB" = "sweeproute" ]; then
  if [ "${SWEEPROUTE_RESTORE_CONFIRM:-}" != "restore" ]; then
    echo "refusing live restore: set SWEEPROUTE_RESTORE_CONFIRM=restore" >&2; exit 1
  fi
  # Pre-restore snapshot so a failed restore is recoverable.
  SNAP="${DATA_DIR:-/data}/backups/pre-restore-$(date -u +%Y%m%dT%H%M%SZ).sql.gz"
  mkdir -p "$(dirname "$SNAP")"
  su - postgres -c "pg_dump --clean --if-exists sweeproute" | gzip -c > "$SNAP.tmp"
  gzip -t "$SNAP.tmp" && mv "$SNAP.tmp" "$SNAP" && chmod 600 "$SNAP"
  echo "[sweeproute-restore] pre-restore snapshot: $SNAP" >&2
else
  su - postgres -c "psql -v ON_ERROR_STOP=1 -Atqc \"SELECT 1 FROM pg_database WHERE datname='$TARGET_DB'\" postgres" \
    | grep -qx 1 || su - postgres -c "createdb '$TARGET_DB'"
fi

if [ "$SRC" = "-" ]; then
  gunzip -c | su - postgres -c "psql -v ON_ERROR_STOP=1 '$TARGET_DB'"
else
  gunzip -c "$SRC" | su - postgres -c "psql -v ON_ERROR_STOP=1 '$TARGET_DB'"
fi
log ok
