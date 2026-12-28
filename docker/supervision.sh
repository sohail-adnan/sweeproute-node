# shellcheck shell=bash
# Container shutdown supervision, sourced by docker/entrypoint.sh.
# Kept separate from the entrypoint so tests can execute the real logic
# with a stub application and a stub stop_postgres instead of matching
# strings in the entrypoint.
#
# Contract:
# - validate_shutdown_budget runs before any side effect and fails closed
#   on a non-integer, out-of-range, or over-budget drain/stop value.
# - SHUTDOWN_BUDGET_SECS is computed from the validated values, never a
#   hardcoded claim, and must stay below the compose stop_grace_period.
# - supervise forwards SIGTERM/SIGINT to the application, drains it for
#   at most NODE_DRAIN_SECS, then calls stop_postgres (entrypoint-defined;
#   a no-op here) and returns the application's real exit code. A graceful
#   drain therefore exits 0, not 143 (128+SIGTERM from the interrupted
#   wait in the supervisor shell).

# Must match stop_grace_period in docker-compose.yml.
COMPOSE_STOP_GRACE_SECS=30

APP_PID=""
NODE_EXIT_CODE=0
SUPERVISION_SIGNALLED=0
SUPERVISION_CLEANED_UP=0
SUPERVISION_EXIT_CAPTURED=0

# Default no-op; the entrypoint redefines this to fast-stop PostgreSQL.
stop_postgres() { :; }

validate_shutdown_budget() {
  NODE_DRAIN_SECS="${NODE_DRAIN_SECS:-20}"
  PG_STOP_SECS="${PG_STOP_SECS:-5}"
  local name value
  for name in NODE_DRAIN_SECS PG_STOP_SECS; do
    value="${!name}"
    # Decimal integer only: rejects signs, spaces, fractions, leading
    # zeros (octal traps in arithmetic) and huge values before any
    # arithmetic is done on them.
    if ! [[ "$value" =~ ^(0|[1-9][0-9]{0,1})$ ]]; then
      echo "[sweeproute] $name must be an integer number of seconds, got: $value" >&2
      return 1
    fi
    if [ "$value" -lt 1 ] || [ "$value" -gt 28 ]; then
      echo "[sweeproute] $name must be between 1 and 28 seconds, got: $value" >&2
      return 1
    fi
  done
  SHUTDOWN_BUDGET_SECS=$((NODE_DRAIN_SECS + PG_STOP_SECS))
  if [ "$SHUTDOWN_BUDGET_SECS" -ge "$COMPOSE_STOP_GRACE_SECS" ]; then
    echo "[sweeproute] shutdown budget ${SHUTDOWN_BUDGET_SECS}s (drain ${NODE_DRAIN_SECS}s + pg stop ${PG_STOP_SECS}s) must be below stop_grace_period ${COMPOSE_STOP_GRACE_SECS}s" >&2
    return 1
  fi
}

supervision_cleanup() {
  if [ "$SUPERVISION_CLEANED_UP" = "1" ]; then return 0; fi
  SUPERVISION_CLEANED_UP=1
  # A second signal during cleanup must not re-enter or cut the drain short;
  # the orchestrator SIGKILLs after the grace period if we overrun.
  trap '' SIGTERM SIGINT
  echo "[sweeproute] shutting down gracefully..."
  if [ -n "${APP_PID:-}" ] && kill -0 "$APP_PID" 2>/dev/null; then
    kill -TERM "$APP_PID" 2>/dev/null || true
    local waited_tenths=0
    local limit_tenths=$((NODE_DRAIN_SECS * 10))
    while kill -0 "$APP_PID" 2>/dev/null && [ "$waited_tenths" -lt "$limit_tenths" ]; do
      sleep 0.1
      waited_tenths=$((waited_tenths + 1))
    done
    if kill -0 "$APP_PID" 2>/dev/null; then
      echo "[sweeproute] node drain timed out after ${NODE_DRAIN_SECS}s; forcing stop" >&2
      kill -KILL "$APP_PID" 2>/dev/null || true
    fi
    NODE_EXIT_CODE=0
    wait "$APP_PID" 2>/dev/null || NODE_EXIT_CODE=$?
    SUPERVISION_EXIT_CAPTURED=1
  fi
  APP_PID=""
  stop_postgres
}

supervision_on_signal() {
  SUPERVISION_SIGNALLED=1
  supervision_cleanup
}

# Run "$@" as the supervised application; return its real exit code.
supervise() {
  validate_shutdown_budget || return 1
  echo "[sweeproute] shutdown budget ${SHUTDOWN_BUDGET_SECS}s (drain ${NODE_DRAIN_SECS}s + pg stop ${PG_STOP_SECS}s, grace ${COMPOSE_STOP_GRACE_SECS}s)"
  trap supervision_on_signal SIGTERM SIGINT
  "$@" &
  APP_PID=$!
  # Signal arrived before the application was launched: drain it now.
  if [ "$SUPERVISION_SIGNALLED" = "1" ]; then
    supervision_cleanup
    return "$NODE_EXIT_CODE"
  fi
  local wait_rc=0
  wait "$APP_PID" || wait_rc=$?
  if [ "$SUPERVISION_EXIT_CAPTURED" = "1" ]; then
    # Cleanup (via the signal trap) already reaped the application and
    # captured its real code. wait_rc here is 128+signal from the
    # interrupted wait and must not overwrite it (the old exit-143 bug).
    :
  elif [ "$SUPERVISION_SIGNALLED" = "1" ] && { [ "$wait_rc" = "143" ] || [ "$wait_rc" = "130" ]; }; then
    # Application had already exited before cleanup could reap it; its
    # code is unrecoverable and the signal was a graceful stop request.
    NODE_EXIT_CODE=0
  else
    NODE_EXIT_CODE="$wait_rc"
  fi
  trap - SIGTERM SIGINT
  supervision_cleanup
  return "$NODE_EXIT_CODE"
}
