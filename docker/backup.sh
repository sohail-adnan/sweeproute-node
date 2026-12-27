#!/usr/bin/env bash
set -euo pipefail

# C25: atomic, integrity-checked PostgreSQL backup.
#   docker exec sweeproute-node /usr/local/bin/sweeproute-backup.sh
#   docker exec sweeproute-node /usr/local/bin/sweeproute-backup.sh - > backup.sql.gz
# A failed/interrupted dump never leaves a partial file at the final path:
# write to a temp file in the same directory, gzip -t it, sha256 sidecar,
# then rename. Retention prunes only our own pattern, never other files.
# This dump holds secret references/fingerprints only: never secret
# values and never the secret master key. Back secrets up separately
# with the encrypted archive tool (docs/SECRET-MANAGER.md):
#   sweeproute-node secret-backup <archive-path>
log() { printf '{"event":"backup","result":"%s","file":"%s"}\n' "$1" "${2:-}"; }

if [ "${1:-}" = "-" ]; then
  su - postgres -c "pg_dump --clean --if-exists sweeproute" | gzip -c
  exit 0
fi

RETENTION="${BACKUP_RETENTION_DAYS:-14}"
case "$RETENTION" in (*[!0-9]*|'') echo "BACKUP_RETENTION_DAYS must be a non-negative integer" >&2; exit 1;; esac
OUT="${1:-${DATA_DIR:-/data}/backups/sweeproute-$(date -u +%Y%m%dT%H%M%SZ).sql.gz}"
DIR="$(dirname "$OUT")"
if [ -L "$DIR" ] || [ -L "$OUT" ]; then echo "backup path is a symlink (fail-closed)" >&2; exit 1; fi
mkdir -p "$DIR"
TMP="$(mktemp "$DIR/.backup.tmp.XXXXXX")"
trap 'rm -f "$TMP"' EXIT
su - postgres -c "pg_dump --clean --if-exists sweeproute" | gzip -c > "$TMP"
gzip -t "$TMP"
chmod 600 "$TMP"
mv "$TMP" "$OUT"
trap - EXIT
if command -v sha256sum >/dev/null 2>&1; then
  (cd "$DIR" && sha256sum "$(basename "$OUT")") > "$OUT.sha256.tmp"
  chmod 600 "$OUT.sha256.tmp"
  mv "$OUT.sha256.tmp" "$OUT.sha256"
fi
# Retention (days, default 14; 0 disables). Only sweeproute-*.sql.gz[.sha256].
if [ "$RETENTION" -gt 0 ]; then
  find "$DIR" -maxdepth 1 -name 'sweeproute-*.sql.gz' -mtime "+$RETENTION" -delete
  find "$DIR" -maxdepth 1 -name 'sweeproute-*.sql.gz.sha256' -mtime "+$RETENTION" -delete
fi
log ok "$(basename "$OUT")"
