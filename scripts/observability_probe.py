#!/usr/bin/env python3
"""C25 probe: backup/restore guards, secret-manager archive, observability.

The live restore drill itself is probe_backup_restore_drill in
scripts/smoke_test.py (runs against the built container in CI). Here the
shell scripts run for real with `su` stubbed (fake pg_dump/psql), proving
the secret-manager archive round-trips without a database or container.
"""
import hashlib
import io
import os
import pathlib
import stat
import subprocess
import sys
import tarfile
import tempfile

ROOT = pathlib.Path(__file__).resolve().parent.parent
CANARY = "canary-secret-value-never-logged"


def need(path, *tokens):
    text = (ROOT / path).read_text()
    for tok in tokens:
        assert tok in text, f"{path} missing {tok!r}"


def run_script(name, args, env, expect_ok=True):
    proc = subprocess.run(
        ["bash", str(ROOT / "docker" / name), *args],
        capture_output=True, text=True, env=env, stdin=subprocess.DEVNULL,
    )
    assert CANARY not in proc.stdout + proc.stderr, "secret value leaked to log"
    if expect_ok:
        assert proc.returncode == 0, f"{name} failed: {proc.stdout} {proc.stderr}"
    return proc


def secret_archive_roundtrip():
    with tempfile.TemporaryDirectory() as tmp:
        base = pathlib.Path(tmp)
        data, secrets, backups = base / "data", base / "secrets", base / "backups"
        secrets.mkdir(parents=True)
        backups.mkdir()
        (secrets / "webhook-test-1").write_text(CANARY)
        (secrets / "webhook-test-1").chmod(0o600)
        (secrets / ".hidden-test").write_text(CANARY)
        (secrets / ".hidden-test").chmod(0o600)
        stub = base / "bin"
        stub.mkdir()
        (stub / "su").write_text(
            "#!/usr/bin/env bash\n"
            'case "$*" in *pg_dump*) echo "-- fake dump";; '
            "*Atqc*) echo 1;; *psql*) cat >/dev/null;; "
            "*) cat >/dev/null;; esac\n"
        )
        (stub / "su").chmod(0o755)
        env = {
            **os.environ,
            "PATH": f"{stub}:{os.environ['PATH']}",
            "DATA_DIR": str(data),
            "SECRET_DIR": str(secrets),
        }
        out = backups / "sweeproute-test.sql.gz"
        run_script("backup.sh", [str(out)], env)
        archive = pathlib.Path(f"{out}.secrets.tar.gz")
        assert archive.is_file(), "backup must archive the secret manager"
        assert stat.S_IMODE(archive.stat().st_mode) == 0o600
        assert pathlib.Path(f"{archive}.sha256").is_file()
        with tarfile.open(archive) as tar:
            assert tar.getnames() == ["./.hidden-test", "./webhook-test-1"], tar.getnames()

        # Scratch drill verifies the archive but never touches live secrets.
        (secrets / "webhook-test-1").write_text("rotated-live-value")
        run_script("restore.sh", [str(out)],
                   {**env, "SWEEPROUTE_RESTORE_DB": "sweeproute_drill"})
        assert (secrets / "webhook-test-1").read_text() == "rotated-live-value"

        # Live restore (confirmed) restores secrets, snapshots the old set.
        run_script("restore.sh", [str(out)],
                   {**env, "SWEEPROUTE_RESTORE_CONFIRM": "restore"})
        assert (secrets / "webhook-test-1").read_text() == CANARY
        assert (secrets / ".hidden-test").read_text() == CANARY
        assert stat.S_IMODE((secrets / "webhook-test-1").stat().st_mode) == 0o600
        snaps = list((data / "backups").glob("pre-restore-*.secrets.tar.gz"))
        assert snaps, "live restore must snapshot current secrets first"

        # A traversal entry is rejected before anything is written.
        evil = backups / "evil.sql.gz"
        evil.write_bytes(out.read_bytes())
        evil_archive = pathlib.Path(f"{evil}.secrets.tar.gz")
        with tarfile.open(evil_archive, "w:gz") as tar:
            info = tarfile.TarInfo("../evil")
            info.size = 1
            tar.addfile(info, io.BytesIO(b"x"))
        digest = hashlib.sha256(evil_archive.read_bytes()).hexdigest()
        pathlib.Path(f"{evil_archive}.sha256").write_text(
            f"{digest}  {evil_archive.name}\n")
        proc = run_script("restore.sh", [str(evil)],
                          {**env, "SWEEPROUTE_RESTORE_CONFIRM": "restore"},
                          expect_ok=False)
        assert proc.returncode != 0, "traversal archive must be rejected"
        assert not (base / "evil").exists()
        assert (secrets / "webhook-test-1").read_text() == CANARY


def main():
    for sh in ("docker/backup.sh", "docker/restore.sh"):
        subprocess.run(["bash", "-n", str(ROOT / sh)], check=True)
    need("docker/backup.sh", "mktemp", "gzip -t", "sha256sum",
         "BACKUP_RETENTION_DAYS", '"event":"backup"', "secrets.tar.gz")
    backup = (ROOT / "docker/backup.sh").read_text()
    assert '> "$OUT"' not in backup, "backup writes directly to final path"
    need("docker/restore.sh", "SWEEPROUTE_RESTORE_CONFIRM", "pre-restore-",
         "gzip -t", "sha256sum -c", "SWEEPROUTE_RESTORE_DB",
         '"event":"restore"', "secrets.tar.gz")
    need("docs/OBSERVABILITY.md", "/health", "26 hours", "submission_unknown",
         "dead-lettered", "never secret")
    need("scripts/smoke_test.py", "probe_backup_restore_drill",
         "sweeproute_drill")
    secret_archive_roundtrip()
    print("[PASS] ci_backup_restore_observability_probe")


if __name__ == "__main__":
    sys.exit(main())
