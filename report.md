# Foundation report: node container supervision (tini PID 1, graceful drain)

- Verdict: **FIXED**
- Base: `main` at `81e0574` (branch `sr-gha-container-supervision-22`)
- Head: commit containing this report on `sr-gha-container-supervision-22`
- Owned files touched:
  - `docker/entrypoint.sh` (modified)
  - `docs/CONTAINER-SUPERVISION.md` (new)
  - `tests/container_supervision_gate.rs` (new)
  - `report.md` (new)
  - `Dockerfile`, `docker-compose.yml` audited, no change required (tini ENTRYPOINT, grace 30s, healthcheck, non-root user, no-new-privileges, loopback bind already present)
- Cargo/package delta: **0** Cargo dependencies added; `Cargo.toml`/`Cargo.lock` unchanged.
- Image delta: container built locally with Docker (`docker build -t sweeproute-node:supervision-audit .`, rc=0); built image `142,435,513` bytes live size (`docker images` reports 586MB including base). No base image baseline existed in this lane, so no relative image-size delta claimed.

## Red / Green (sweeproute-tdd)

Toolchain: `cargo +1.101.0` (Rust 1.101.0 installed in runner).

- Red: `cargo +1.101.0 test --locked --test container_supervision_gate`
  - `4` tests: **1 passed, 3 failed** (exec gate, shutdown budget gate, supervision doc gate).
- Green: `cargo +1.101.0 test --locked --test container_supervision_gate`
  - `4` tests: **4 passed, 0 failed**.
- `cargo +1.101.0 check --locked --workspace`: **rc=0**.
- `shellcheck docker/entrypoint.sh`: only pre-existing SC2155 on the preserved `SESSION_SECRET` line; new `SHUTDOWN_BUDGET_SECS` has an explicit SC2034 disable comment.

## File:line evidence

- `Dockerfile:17` installs `tini`; `Dockerfile:20` creates non-root `sweeproute`; `Dockerfile:35-36` healthcheck `/health`; `Dockerfile:38` `ENTRYPOINT ["/usr/bin/tini", "--", "/usr/local/bin/sweeproute-entrypoint.sh"]`.
- `docker/entrypoint.sh:15,18,26,31-33,39,44-45,50,55-57` secret symlink refusals, `0700`/`0600` permissions, ownership, and generated secret lines preserved byte-for-byte.
- `docker/entrypoint.sh:103-132` bounded drain supervisor: `NODE_DRAIN_SECS=20`, `PG_STOP_SECS=5`, `SHUTDOWN_BUDGET_SECS=25`; `trap cleanup SIGTERM SIGINT`; sends `kill -TERM "$APP_PID"` before `pg_ctl ... -m fast stop`.
- `docker/entrypoint.sh:138-143` node launched via `exec setpriv --reuid=sweeproute --regid=sweeproute --init-groups /usr/local/bin/sweeproute-node`, then waited and cleaned up on any exit.
- `docker-compose.yml:6` `restart: unless-stopped`; `:7` `stop_grace_period: 30s`; `:8-9` `no-new-privileges:true`; `:12` loopback-only `127.0.0.1:8080:8080`; `:20-25` healthcheck `/health`; no `docker.sock`, no `privileged`.
- `docs/CONTAINER-SUPERVISION.md` records audit, signal flow, tini vs conditional s6-overlay decision, and rejection of Docker socket/Bollard supervision.
- `tests/container_supervision_gate.rs` static gates cover tini PID1, exec node path, SIGTERM/SIGINT drain order, grace budget, healthcheck, no docker.sock/privileged, secret permission lines, and doc contract.

## Docker build/run proof (runner permits Docker)

- `docker build -t sweeproute-node:supervision-audit .` rc=0.
- Run with testnet/dev env (`ALLOW_DEV_DEFAULTS=true`, expected dev `INIT_CODE_HASH`), `docker top` showed:
  - PID 1: `/usr/bin/tini -- /usr/local/bin/sweeproute-entrypoint.sh`
  - entrypoint bash as tini child; node process `sweeproute-node` running as user `sweeproute-node` (uid 999)
  - embedded PostgreSQL running as `postgres`.
- `GET /health` returned `{"status":"ok"}`.
- `docker stop --time=30` completed in **1s**: logs showed `graceful shutdown signal broadcast to workers`, every worker stopped, `all workers stopped cleanly`, then PostgreSQL `waiting for server to shut down.... done / server stopped`.
- Crash-exit path also exercised (bad `INIT_CODE_HASH` panic): cleanup still fast-stopped PostgreSQL.

## Library utilization (Sohail 2026-12-28)

- Registry `workspace/sweeproute-foundation-mvp1-mvp2-20261228/LIBRARY-UTILIZATION.md` and `sweeproute-core` source are not present in this repo/lane (noted gap; not requested).
- Capabilities used: existing OS package `tini` (PID 1 signal forwarding/zombie reaping) + existing Debian `postgresql` tooling (`pg_ctl -m fast stop`); no new Rust library applicable.
- Utilization before/after: **N/A** (no applicable library dependency in this packet; Cargo deps unchanged); no unused dependency added.
- Glue lines added: **31 added / 5 removed = +26 net** in `docker/entrypoint.sh` (bounded drain + cleanup guard); `docs` 55 lines, test 205 lines.
- Hand-rolled lines deleted: **0** (no library replacement; existing operational shell glue was tightened).
- Waiver: registry file is absent in this lane; container supervision/PID1 is provided by existing `tini`, and the only custom glue is the minimal signal-drain → `pg_ctl` sequencing required for embedded PostgreSQL. No maintained Rust 1.101.0 library is needed or introduced.

## Gaps / notes

- Toolchain clause: runner used `rustc 1.101.0` explicitly; repo `rust-toolchain.toml` still pins `1.95.0` and `Cargo.toml` stays `edition = "2021"` / `rust-version = "1.85"` because those files are outside this packet's owned-file list. `cargo clippy` on 1.101.0 fails on **pre-existing untouched** files with new Rust 1.101 `assert_is_empty`/pedantic lints; our new test file had no clippy diagnostics. No silent downgrade was used.
- Literal “no shell left as parent”: node is execed directly from a subshell (no intermediate wrapper shell), but the entrypoint bash process remains as signal/shutdown supervisor because embedded PostgreSQL must be fast-stopped after node drains. Removing that shell would require node or s6-overlay to own PostgreSQL shutdown; tini alone cannot sequence post-node cleanup. Default supervision remains tini; s6-overlay not installed.
- Cache/secret foundation PRs are unmerged; this packet stands alone from `main` and does not rely on their modules.
- No push/merge/deploy performed by this lane; testnet/dev only; no secrets printed or committed.
