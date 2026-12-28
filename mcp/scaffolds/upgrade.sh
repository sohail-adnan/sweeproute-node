#!/usr/bin/env bash
# Scaffold: back up secrets, then rebuild/reinstall from source.
set -euo pipefail
cd "$(dirname "$0")/../.."
BACKUP_PATH="${1:-/tmp/secrets-backup.srbk}"
if command -v sweeproute-node >/dev/null 2>&1; then
    sweeproute-node secret-backup "$BACKUP_PATH"
    echo "Secrets backed up to $BACKUP_PATH"
else
    echo "ERROR: sweeproute-node not found; nothing to back up or upgrade" >&2
    exit 1
fi
./installer.sh install
echo "Upgrade complete (binary rebuilt from INSTALL_REF; run --quick-config only for a fresh install, it refuses to overwrite)"
