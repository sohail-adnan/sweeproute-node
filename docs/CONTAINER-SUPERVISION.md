# Container supervision (tini PID 1, graceful drain)

Shutdown logic lives in `docker/supervision.sh`, sourced by
`docker/entrypoint.sh`. Proof lives in `tests/container_supervision_gate.rs`,
which executes that logic with a stub application and stub PostgreSQL stop:
graceful SIGTERM/SIGINT exit, crash-code propagation, drain timeout, and
env validation are behavioural tests, not string matches.

## Audit result

| Requirement | State | Evidence |
| --- | --- | --- |
| tini is PID 1 | Present | `Dockerfile` installs `tini` and sets `ENTRYPOINT ["/usr/bin/tini", "--", "/usr/local/bin/sweeproute-entrypoint.sh"]`. tini forwards signals to its child and reaps orphaned zombies. |
| Entrypoint launches node without a wrapper shell on the node exec path | Fixed | `supervise` in `docker/supervision.sh` backgrounds `setpriv ... sweeproute-node` directly; no shell sits between supervisor and node. |
| SIGTERM drains node, then stops embedded PostgreSQL | Fixed | `supervise` traps SIGTERM/SIGINT, forwards TERM to the node, drains up to `NODE_DRAIN_SECS` (default 20), then `stop_postgres` runs `pg_ctl -m fast stop` under `timeout $PG_STOP_SECS` (default 5). |
| SIGINT uses the same path | Present | Same trap as SIGTERM; behavioural test covers both. |
| Shutdown fits `stop_grace_period` | Verified | `SHUTDOWN_BUDGET_SECS` is computed as `NODE_DRAIN_SECS + PG_STOP_SECS` (default 25) and validated at startup to stay below compose `stop_grace_period: 30s`. |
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
hard-kill PostgreSQL. Node itself is backgrounded directly by `supervise`
so there is no wrapper shell between the entrypoint and the node process
image.

On `SIGTERM` or `SIGINT`, tini forwards the signal to the entrypoint shell,
the trap sends `TERM` to node (node's `tokio::signal` handler drains HTTP
and workers), waits up to `NODE_DRAIN_SECS`, then stops PostgreSQL fast
within `PG_STOP_SECS`. The whole sequence fits inside the 30s compose
`stop_grace_period`.

## Exit codes and env validation

- Graceful drain: entrypoint exits with the node's real code (0). The
  interrupted supervisor `wait` returns 143 (128+SIGTERM); that value must
  never overwrite the code captured during cleanup.
- Crash: the node's crash code propagates unchanged.
- Drain timeout: node is SIGKILLed after `NODE_DRAIN_SECS`; exit 137.
- `NODE_DRAIN_SECS` and `PG_STOP_SECS` are validated before any side
  effect: decimal integers 1-28, sum strictly below the 30s grace period.
  Anything else (text, sign, fraction, leading zero, huge value, over
  budget) fails startup closed with a named error. Operators who lower
  the orchestrator grace period below the computed budget must lower
  these values to match.

## s6-overlay decision

s6-overlay is **not installed** and the default stays tini. The audit found
no multi-process requirement that tini plus the finite drain supervisor
cannot meet: there is one application process tree (node workers are Tokio
tasks/threads) and one embedded PostgreSQL daemon that is started and
stopped by the entrypoint. s6-overlay remains a conditional option only if
a future packet proves a supervision need tini cannot satisfy; Docker
socket/Bollard-based supervision is rejected and not present.

## Verification limits

Behavioural tests execute the supervision library; Dockerfile/compose
wiring and secret-handling lines remain static contract checks because a
unit test cannot build the image. A full `docker build` plus graceful
`docker stop` run is still the end-to-end proof and is not claimed from
unit tests alone.
