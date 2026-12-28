# Container supervision (tini PID 1, graceful drain)

Packet: foundation lane `node container supervision`, audited 2026-12-28 on
base `main` (`81e0574`). Test-driven proof lives in
`tests/container_supervision_gate.rs` (sweeproute-tdd: red gates first, then
minimal fixes, then green gates).

## Audit result

| Requirement | State | Evidence |
| --- | --- | --- |
| tini is PID 1 | Present | `Dockerfile` installs `tini` and sets `ENTRYPOINT ["/usr/bin/tini", "--", "/usr/local/bin/sweeproute-entrypoint.sh"]`. tini forwards signals to its child and reaps orphaned zombies. |
| Entrypoint launches node without a wrapper shell on the node exec path | Fixed | `docker/entrypoint.sh` runs `( exec setpriv ... sweeproute-node ) &`; the subshell image is replaced by `setpriv` → node. |
| SIGTERM drains node, then stops embedded PostgreSQL | Fixed | `docker/entrypoint.sh` trap `cleanup SIGTERM SIGINT`; `cleanup` sends `kill -TERM "$APP_PID"`, waits up to `NODE_DRAIN_SECS=20`, then runs `pg_ctl -m fast stop` with a 5s `timeout`. |
| SIGINT uses the same path | Present | Same `trap cleanup SIGTERM SIGINT` as SIGTERM. |
| Shutdown fits `stop_grace_period` | Verified | Budget `SHUTDOWN_BUDGET_SECS=25` < compose `stop_grace_period: 30s`; no grace increase was needed. |
| Healthcheck | Unchanged | Dockerfile and compose probe `/health` on loopback. |
| Restart policy | Unchanged | `restart: unless-stopped`. |
| Non-root app user | Preserved | `sweeproute` system user; node started via `setpriv --reuid=sweeproute --regid=sweeproute --init-groups`. PostgreSQL runs as `postgres`. |
| No new privileges / no Docker socket | Preserved | compose `security_opt: no-new-privileges:true`, loopback-only port bind, no `docker.sock`, no `privileged` mode, no Docker API/Bollard client. |
| Secret handling preserved | Byte-for-byte | All symlink refusals, `chmod 700`/`600`, `chown`, and `openssl rand` secret generation lines remain unchanged. No secret value is printed or committed. |

## Why the entrypoint shell stays as shutdown supervisor

`tini` is PID 1 and provides signal forwarding and zombie reaping. The
entrypoint shell is still required after node startup to execute two
sequential actions that tini alone cannot order: wait for the drained node
process to exit, then issue `pg_ctl -m fast stop` for the embedded
PostgreSQL cluster. Without that supervisor, exiting the container would
hard-kill PostgreSQL. Node itself is launched through `exec` inside a
subshell so there is no wrapper shell between the entrypoint and the node
process image.

On `SIGTERM` or `SIGINT`, tini forwards the signal to the entrypoint shell,
the trap sends `TERM` to node (node's `tokio::signal` handler drains HTTP
and workers), waits up to 20s, then stops PostgreSQL fast within the
remaining 5s. The whole sequence fits inside the 30s compose
`stop_grace_period`.

## s6-overlay decision

s6-overlay is **not installed** and the default stays tini. The audit found
no multi-process requirement that tini plus the finite drain supervisor
cannot meet: there is one application process tree (node workers are Tokio
tasks/threads) and one embedded PostgreSQL daemon that is started and
stopped by the entrypoint. s6-overlay remains a conditional option only if
a future packet proves a supervision need tini cannot satisfy; Docker
socket/Bollard-based supervision is rejected and not present.

## Verification limits

Static gates and Rust checks prove file contracts. Container build/run
proof with Docker is recorded in `report.md` with actual `rc` and image-size
delta (or an explicit gap when the runner cannot expose a Docker daemon).
The audit does not claim build/run success from static gates alone; successful
`docker build`, healthcheck probe, and graceful `docker stop` are asserted only
when confirmed in the runner environment.
