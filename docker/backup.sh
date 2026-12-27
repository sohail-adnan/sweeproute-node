#!/usr/bin/env bash
set -euo pipefail

# C25/C13: atomic, integrity-checked backup of PostgreSQL AND the node
# secret manager. The database holds only secret:// references, so a
# database-only backup cannot restore TOTP/webhook values on a new host:
# every file backup also writes "<out>.secrets.tar.gz" (0600, sha256
# sidecar) holding the flat secret-provider files. Values are never
# logged; encrypt before off-host transfer (docs/OBSERVABILITY.md).
#   docker exec sweeproute-node /usr/local/bin/sweeproute-backup.sh
#   docker exec sweeproute-node /usr/local/bin/sweeproute-backup.sh - > backup.sql.gz
# Streaming mode is database-only (one stream cannot carry both) and
# says so on stderr. A failed dump/archive never leaves a partial file
# at a final path: temp file, gzip -t, then rename. The secret archive
# holds ciphertext files only and never the master key; the master key
# is backed up only inside the passphrase-encrypted archive tool
# (sweeproute-node secret-backup, docs/SECRET-MANAGER.md).
log() { printf '{"event":"backup","result":"%s","file":"%s","secrets":"%s"}\n' "$1" "${2:-}" "${3:-}"; }

if [ "${1:-}" = "-" ]; then
  echo "warning: streaming backup is database-only; secret manager not included" >&2
  su - postgres -c "pg_dump --clean --if-exists sweeproute" | gzip -c
  exit 0
fi

RETENTION="${BACKUP_RETENTION_DAYS:-14}"
case "$RETENTION" in (*[!0-9]*|'') echo "BACKUP_RETENTION_DAYS must be a non-negative integer" >&2; exit 1;; esac
OUT="${1:-${DATA_DIR:-/data}/backups/sweeproute-$(date -u +%Y%m%dT%H%M%SZ).sql.gz}"
DIR="$(dirname "$OUT")"
if [ -L "$DIR" ] || [ -L "$OUT" ]; then echo "backup path is a symlink (fail-closed)" >&2; exit 1; fi
SECRET_DIR="${SECRET_DIR:-${DATA_DIR:-/data}/secrets}"
if [ -L "$SECRET_DIR" ] || [ ! -d "$SECRET_DIR" ]; then
  echo "secret manager directory missing or symlinked (fail-closed, backup would be incomplete)" >&2
  exit 1
fi
mkdir -p "$DIR"
TMP="$(mktemp "$DIR/.backup.tmp.XXXXXX")"
TMP_SEC="$(mktemp "$DIR/.secrets.tmp.XXXXXX")"
trap 'rm -f "$TMP" "$TMP_SEC"' EXIT
su - postgres -c "pg_dump --clean --if-exists sweeproute" | gzip -c > "$TMP"
gzip -t "$TMP"
# Flat regular files only, provider name charset only, no in-flight tmp
# files: anything else in the secret directory fails the backup closed
# instead of being silently copied or skipped.
if [ -n "$(find "$SECRET_DIR" -mindepth 1 -maxdepth 1 ! -type f ! -name '.*.tmp-*' -print -quit)" ]; then
  echo "non-regular entry in secret manager directory (fail-closed)" >&2; exit 1
fi
mapfile -t NAMES < <(find "$SECRET_DIR" -maxdepth 1 -type f ! -name '.*.tmp-*' -printf '%f\n' | sort)
for name in "${NAMES[@]}"; do
  case "$name" in
    ''|.|..|*..*|*[!A-Za-z0-9._-]*)
      echo "unexpected file in secret manager directory (fail-closed)" >&2; exit 1;;
  esac
done
if [ "${#NAMES[@]}" -gt 0 ]; then
  printf './%s\n' "${NAMES[@]}" | tar -czf "$TMP_SEC" -C "$SECRET_DIR" -T -
else
  tar -czf "$TMP_SEC" --files-from /dev/null
fi
gzip -t "$TMP_SEC"
chmod 600 "$TMP" "$TMP_SEC"
mv "$TMP" "$OUT"
mv "$TMP_SEC" "$OUT.secrets.tar.gz"
trap - EXIT
if command -v sha256sum >/dev/null 2>&1; then
  for f in "$OUT" "$OUT.secrets.tar.gz"; do
    SIDE_TMP="$(mktemp "$DIR/.sha256.tmp.XXXXXX")"
    (cd "$DIR" && sha256sum "$(basename "$f")") > "$SIDE_TMP"
    chmod 600 "$SIDE_TMP"
    mv "$SIDE_TMP" "$f.sha256"
  done
fi
# Retention (days, default 14; 0 disables). Only our own patterns.
if [ "$RETENTION" -gt 0 ]; then
  for pat in 'sweeproute-*.sql.gz' 'sweeproute-*.sql.gz.sha256' \
             'sweeproute-*.sql.gz.secrets.tar.gz' \
             'sweeproute-*.sql.gz.secrets.tar.gz.sha256'; do
    find "$DIR" -maxdepth 1 -name "$pat" -mtime "+$RETENTION" -delete
  done
fi
log ok "$(basename "$OUT")" "$(basename "$OUT.secrets.tar.gz")"
