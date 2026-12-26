#!/usr/bin/env python3
"""C25 static probe: backup/restore guards + observability doc exist.

The live restore drill itself is probe_backup_restore_drill in
scripts/smoke_test.py (runs against the built container in CI).
"""
import pathlib
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent


def need(path, *tokens):
    text = (ROOT / path).read_text()
    for tok in tokens:
        assert tok in text, f"{path} missing {tok!r}"


def main():
    for sh in ("docker/backup.sh", "docker/restore.sh"):
        subprocess.run(["bash", "-n", str(ROOT / sh)], check=True)
    need("docker/backup.sh", "mktemp", "gzip -t", "sha256sum",
         "BACKUP_RETENTION_DAYS", '"event":"backup"')
    # Partial dumps must never land at the final path.
    backup = (ROOT / "docker/backup.sh").read_text()
    assert '> "$OUT"' not in backup, "backup writes directly to final path"
    need("docker/restore.sh", "SWEEPROUTE_RESTORE_CONFIRM", "pre-restore-",
         "gzip -t", "sha256sum -c", "SWEEPROUTE_RESTORE_DB",
         '"event":"restore"')
    need("docs/OBSERVABILITY.md", "/health", "26 hours", "submission_unknown",
         "dead-lettered", "never secret")
    need("scripts/smoke_test.py", "probe_backup_restore_drill",
         "sweeproute_drill")
    print("[PASS] ci_backup_restore_observability_probe")


if __name__ == "__main__":
    sys.exit(main())
