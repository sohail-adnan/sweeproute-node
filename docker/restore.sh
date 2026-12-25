#!/usr/bin/env bash
set -euo pipefail

# Run inside the container:
#   docker exec -i sweeproute-node /usr/local/bin/sweeproute-restore.sh < backup.sql.gz
#   docker exec sweeproute-node /usr/local/bin/sweeproute-restore.sh /data/backups/file.sql.gz
SRC="${1:--}"
if [ "$SRC" = "-" ]; then
  gunzip -c | su - postgres -c "psql -v ON_ERROR_STOP=1 sweeproute"
else
  if [ ! -f "$SRC" ]; then
    echo "backup file not found: $SRC" >&2
    exit 1
  fi
  gunzip -c "$SRC" | su - postgres -c "psql -v ON_ERROR_STOP=1 sweeproute"
fi
echo "[sweeproute-restore] restore complete"
