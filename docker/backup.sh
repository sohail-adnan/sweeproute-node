#!/usr/bin/env bash
set -euo pipefail

# Run inside the container: docker exec sweeproute-node /usr/local/bin/sweeproute-backup.sh
# Or redirect stdout to host: docker exec sweeproute-node /usr/local/bin/sweeproute-backup.sh - > backup.sql.gz
if [ "${1:-}" = "-" ]; then
  su - postgres -c "pg_dump --clean --if-exists sweeproute" | gzip -c
else
  OUT="${1:-${DATA_DIR:-/data}/backups/sweeproute-$(date -u +%Y%m%dT%H%M%SZ).sql.gz}"
  mkdir -p "$(dirname "$OUT")"
  su - postgres -c "pg_dump --clean --if-exists sweeproute" | gzip -c > "$OUT"
  chmod 600 "$OUT"
  echo "[sweeproute-backup] wrote $OUT"
fi
