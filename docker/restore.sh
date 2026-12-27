#!/usr/bin/env bash
set -euo pipefail

# C25/C13: guarded restore of PostgreSQL and, on live restore, the node
# secret manager archive ("<backup>.secrets.tar.gz") written by backup.sh.
# Live restore is destructive, so it needs an explicit confirm and first
# snapshots both the database and the current secrets; a corrupt or
# unsafe archive is rejected before anything is touched. A scratch
# drill verifies the secret archive but never extracts it over the live
# secret directory. Secret values are never logged.
#   SWEEPROUTE_RESTORE_CONFIRM=restore docker exec -e SWEEPROUTE_RESTORE_CONFIRM \
#     sweeproute-node /usr/local/bin/sweeproute-restore.sh /data/backups/file.sql.gz
# Drill into a scratch database (no confirm, no snapshot, created if absent):
#   docker exec -e SWEEPROUTE_RESTORE_DB=sweeproute_drill sweeproute-node \
#     /usr/local/bin/sweeproute-restore.sh /data/backups/file.sql.gz
SRC="${1:--}"
TARGET_DB="${SWEEPROUTE_RESTORE_DB:-sweeproute}"
case "$TARGET_DB" in (*[!a-z0-9_]*|'') echo "invalid SWEEPROUTE_RESTORE_DB" >&2; exit 1;; esac
log() { printf '{"event":"restore","result":"%s","target":"%s"}\n' "$1" "$TARGET_DB"; }
SECRET_DIR="${SECRET_DIR:-${DATA_DIR:-/data}/secrets}"
STAGE=""
STDIN_TMP=""
cleanup_stage() {
  if [ -n "$STAGE" ]; then rm -rf "$STAGE"; fi
  if [ -n "$STDIN_TMP" ]; then rm -f "$STDIN_TMP"; fi
}

if [ "$SRC" = "-" ]; then
  # Buffer stdin so a corrupt archive is rejected before anything mutates.
  # Stdin carries the database only; secrets restore needs a file backup.
  SRC="$(mktemp)"
  STDIN_TMP="$SRC"
  trap cleanup_stage EXIT
  cat > "$SRC"
fi
if [ ! -f "$SRC" ]; then
  echo "backup file not found: $SRC" >&2; exit 1
fi
gzip -t "$SRC"
if [ -f "$SRC.sha256" ] && command -v sha256sum >/dev/null 2>&1; then
  (cd "$(dirname "$SRC")" && sha256sum -c "$(basename "$SRC").sha256" >/dev/null)
fi

# Verify the secret archive (integrity + entry safety) before any
# mutation, for drill and live restore alike. Entries must be flat
# regular files with provider names: no traversal, absolute paths,
# subdirectories, symlinks or devices.
SECRETS_SRC="$SRC.secrets.tar.gz"
HAVE_SECRETS=0
if [ -f "$SECRETS_SRC" ]; then
  HAVE_SECRETS=1
  gzip -t "$SECRETS_SRC"
  if [ -f "$SECRETS_SRC.sha256" ] && command -v sha256sum >/dev/null 2>&1; then
    (cd "$(dirname "$SECRETS_SRC")" && sha256sum -c "$(basename "$SECRETS_SRC").sha256" >/dev/null)
  fi
  while IFS= read -r entry; do
    case "$entry" in
      ./) ;;
      ./[A-Za-z0-9._-]*)
        case "${entry#./}" in
          ''|.|..|*..*|*/*|*[!A-Za-z0-9._-]*)
            echo "unsafe entry in secret archive (fail-closed)" >&2; exit 1;;
        esac;;
      *) echo "unsafe entry in secret archive (fail-closed)" >&2; exit 1;;
    esac
  done < <(tar -tzf "$SECRETS_SRC")
  # First column of verbose listing is the entry type: '-' regular only.
  if tar -tvzf "$SECRETS_SRC" | grep -qvE '^-'; then
    echo "non-regular entry in secret archive (fail-closed)" >&2; exit 1
  fi
else
  echo "warning: no secret manager archive beside backup; database references may dangle" >&2
fi

if [ "$TARGET_DB" = "sweeproute" ]; then
  if [ "${SWEEPROUTE_RESTORE_CONFIRM:-}" != "restore" ]; then
    echo "refusing live restore: set SWEEPROUTE_RESTORE_CONFIRM=restore" >&2; exit 1
  fi
  # Pre-restore snapshots so a failed restore is recoverable.
  SNAP="${DATA_DIR:-/data}/backups/pre-restore-$(date -u +%Y%m%dT%H%M%SZ).sql.gz"
  mkdir -p "$(dirname "$SNAP")"
  SNAP_TMP="$(mktemp "$(dirname "$SNAP")/.snap.tmp.XXXXXX")"
  su - postgres -c "pg_dump --clean --if-exists sweeproute" | gzip -c > "$SNAP_TMP"
  # Separate commands: a failed snapshot check must abort under set -e,
  # which does not fire for non-final commands in an && list.
  gzip -t "$SNAP_TMP"
  chmod 600 "$SNAP_TMP"
  mv "$SNAP_TMP" "$SNAP"
  if [ -d "$SECRET_DIR" ]; then
    mapfile -t CUR < <(find "$SECRET_DIR" -maxdepth 1 -type f ! -name '.*.tmp-*' -printf '%f\n' | sort)
    if [ "${#CUR[@]}" -gt 0 ]; then
      SEC_SNAP_TMP="$(mktemp "$(dirname "$SNAP")/.snap-sec.tmp.XXXXXX")"
      printf './%s\n' "${CUR[@]}" | tar -czf "$SEC_SNAP_TMP" -C "$SECRET_DIR" -T -
    else
      SEC_SNAP_TMP="$(mktemp "$(dirname "$SNAP")/.snap-sec.tmp.XXXXXX")"
      tar -czf "$SEC_SNAP_TMP" --files-from /dev/null
    fi
    gzip -t "$SEC_SNAP_TMP"
    chmod 600 "$SEC_SNAP_TMP"
    mv "$SEC_SNAP_TMP" "$SNAP.secrets.tar.gz"
  fi
  echo "[sweeproute-restore] pre-restore snapshot: $SNAP" >&2
  # Stage extracted secrets beside the live directory (same filesystem)
  # before touching the database, so extraction failure mutates nothing.
  if [ "$HAVE_SECRETS" = 1 ]; then
    mkdir -p "$SECRET_DIR"
    STAGE="$(mktemp -d "$(dirname "$SECRET_DIR")/.secrets-restore.XXXXXX")"
    trap cleanup_stage EXIT
    chmod 700 "$STAGE"
    tar -xzf "$SECRETS_SRC" -C "$STAGE" --no-same-owner --no-same-permissions
    find "$STAGE" -maxdepth 1 -type f -exec chmod 600 {} +
  fi
else
  su - postgres -c "psql -v ON_ERROR_STOP=1 -Atqc \"SELECT 1 FROM pg_database WHERE datname='$TARGET_DB'\" postgres" \
    | grep -qx 1 || su - postgres -c "createdb '$TARGET_DB'"
fi

gunzip -c "$SRC" | su - postgres -c "psql -v ON_ERROR_STOP=1 '$TARGET_DB'"

# Database restored: swap the staged secret set in as one set (old
# provider files removed, staged files renamed in, owner-only).
if [ -n "$STAGE" ]; then
  find "$SECRET_DIR" -maxdepth 1 -type f ! -name '.*.tmp-*' -delete
  find "$STAGE" -maxdepth 1 -type f -print0 |
    while IFS= read -r -d '' f; do
      mv "$f" "$SECRET_DIR/$(basename "$f")"
    done
  chmod 700 "$SECRET_DIR"
  if id sweeproute >/dev/null 2>&1; then
    chown sweeproute:sweeproute "$SECRET_DIR"
    find "$SECRET_DIR" -maxdepth 1 -type f -exec chown sweeproute:sweeproute {} +
  fi
  cleanup_stage
  STAGE=""
  trap - EXIT
fi
log ok
