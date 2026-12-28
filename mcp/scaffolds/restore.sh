#!/usr/bin/env bash
# Scaffold: restore an encrypted secret-manager backup.
# The node itself requires SWEEPROUTE_RESTORE_CONFIRM for a live
# restore; this scaffold does not bypass that confirmation.
set -euo pipefail
BACKUP_PATH="${1:-/tmp/secrets-backup.srbk}"
PASSPHRASE_FILE="${SECRET_BACKUP_PASSPHRASE_FILE:-$HOME/.sweeproute/secrets/backup-passphrase}"
[[ -f "$BACKUP_PATH" ]] || { echo "ERROR: backup file not found: $BACKUP_PATH" >&2; exit 1; }
[[ -f "$PASSPHRASE_FILE" ]] || { echo "ERROR: passphrase file not found: $PASSPHRASE_FILE" >&2; exit 1; }
command -v sweeproute-node >/dev/null 2>&1 || { echo "ERROR: sweeproute-node not found" >&2; exit 1; }
SECRET_BACKUP_PASSPHRASE_FILE="$PASSPHRASE_FILE" sweeproute-node secret-restore "$BACKUP_PATH"
echo "Restore complete"
