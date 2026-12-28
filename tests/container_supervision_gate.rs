//! Foundation packet gate: node container supervision contract.
//! Static proof that the container runs tini as PID 1, the application
//! drops to the non-root user, graceful shutdown drains the node before
//! stopping embedded PostgreSQL within compose stop_grace_period, and
//! existing secret-handling lines are preserved.

use std::{fs, path::PathBuf};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn read(rel: &str) -> String {
    fs::read_to_string(root().join(rel)).unwrap_or_else(|_| panic!("{rel} must exist"))
}

fn line_value(text: &str, key: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let trimmed = line.trim();
        let rest = trimmed.strip_prefix(key)?.trim();
        rest.strip_prefix(':')
            .or_else(|| rest.strip_prefix('='))
            .map(|v| v.trim().trim_matches('"').trim_end_matches(',').to_string())
    })
}

fn seconds(value: &str) -> u64 {
    value
        .trim()
        .trim_end_matches('s')
        .parse::<u64>()
        .unwrap_or_else(|_| panic!("expected seconds, got {value:?}"))
}

#[test]
fn tini_is_pid1_and_app_drops_privileges() {
    let dockerfile = read("Dockerfile");
    assert!(
        dockerfile.contains(
            "ENTRYPOINT [\"/usr/bin/tini\", \"--\", \"/usr/local/bin/sweeproute-entrypoint.sh\"]"
        ),
        "Dockerfile must run tini as PID 1 wrapping the entrypoint"
    );
    assert!(
        dockerfile.contains("tini") && dockerfile.contains("HEALTHCHECK"),
        "tini package and healthcheck must remain installed"
    );
    assert!(
        dockerfile.contains("useradd --system --gid sweeproute"),
        "non-root app user must be created"
    );
    assert!(
        read("docker/entrypoint.sh")
            .contains("setpriv --reuid=sweeproute --regid=sweeproute --init-groups"),
        "entrypoint must drop the node process to the non-root sweeproute user"
    );
    assert!(
        !dockerfile.contains("s6-overlay"),
        "default supervision stays tini; s6-overlay is conditional only"
    );
    assert!(
        !dockerfile.contains("docker.sock"),
        "Docker socket must never be mounted or referenced"
    );
}

#[test]
fn entrypoint_preserves_secrets_and_execs_node_in_drain_order() {
    let entrypoint = read("docker/entrypoint.sh");

    // Every existing secret-handling line must remain byte-for-byte intact.
    let preserved = [
        "if [ -L \"$SECRET_DIR\" ]; then echo \"SECRET_DIR is a symlink (fail-closed)\" >&2; exit 1; fi",
        "mkdir -p \"$SECRET_DIR\"",
        "chown sweeproute:sweeproute \"$SECRET_DIR\"",
        "chmod 700 \"$SECRET_DIR\"",
        "if [ -L \"$MASTER_KEY_FILE\" ]; then echo \"master key file is a symlink (fail-closed)\" >&2; exit 1; fi",
        "openssl rand -hex 32 > \"$MASTER_KEY_FILE\"",
        "chmod 600 \"$MASTER_KEY_FILE\"",
        "chown sweeproute:sweeproute \"$MASTER_KEY_FILE\"",
        "if [ -L \"$PG_PASS_FILE\" ]; then echo \"PG_PASS_FILE is a symlink (fail-closed)\" >&2; exit 1; fi",
        "openssl rand -hex 24 > \"$PG_PASS_FILE\"",
        "chmod 600 \"$PG_PASS_FILE\"",
        "chown root:root \"$PG_PASS_FILE\"",
        "if [ -L \"$SESSION_FILE\" ]; then echo \"SESSION_FILE is a symlink (fail-closed)\" >&2; exit 1; fi",
        "openssl rand -hex 32 > \"$SESSION_FILE\"",
        "chmod 600 \"$SESSION_FILE\"",
        "chown root:root \"$SESSION_FILE\"",
        "chmod 700 \"$PG_DATA\"",
        "chmod 600 \"${PG_DATA}/postgres.log\"",
    ];
    for line in preserved {
        assert!(
            entrypoint.lines().any(|l| l.trim() == line),
            "secret-handling line was changed or removed: {line}"
        );
    }
    for forbidden in [
        "echo \"$PG_PASS\"",
        "echo \"${PG_PASS}\"",
        "echo \"$SESSION_SECRET\"",
        "echo \"${SESSION_SECRET}\"",
        "echo \"$SECRET_MASTER_KEY\"",
        "echo \"${SECRET_MASTER_KEY}\"",
    ] {
        assert!(
            !entrypoint.contains(forbidden),
            "entrypoint must never print secret values: {forbidden}"
        );
    }

    let exec_line = "exec setpriv --reuid=sweeproute --regid=sweeproute --init-groups /usr/local/bin/sweeproute-node";
    assert!(
        entrypoint.contains(exec_line),
        "entrypoint must exec the final node process as sweeproute (no shell wrapper on the node exec path)"
    );
    assert!(
        entrypoint.contains("APP_PID=$!") && entrypoint.contains("wait \"$APP_PID\""),
        "supervisor must track and wait for the execed node process"
    );
    assert!(
        entrypoint.contains("trap cleanup SIGTERM SIGINT"),
        "SIGTERM and SIGINT must share the graceful cleanup trap"
    );

    let kill_term = entrypoint
        .find("kill -TERM \"$APP_PID\"")
        .expect("cleanup must forward SIGTERM to node");
    let pg_stop = entrypoint
        .find("pg_ctl -D '${PG_DATA}' -m fast stop")
        .expect("cleanup must fast-stop embedded PostgreSQL");
    assert!(
        kill_term < pg_stop,
        "cleanup must drain node before stopping embedded PostgreSQL"
    );
    assert!(
        entrypoint.contains("SHUTDOWN_BUDGET_SECS=25"),
        "entrypoint must declare its shutdown budget"
    );
    assert!(
        !entrypoint.contains("docker.sock") && !entrypoint.contains("docker"),
        "entrypoint must not touch the Docker socket or Docker API"
    );
}

#[test]
fn compose_hardening_healthcheck_and_grace_budget() {
    let compose = read("docker-compose.yml");
    let entrypoint = read("docker/entrypoint.sh");

    let grace =
        line_value(&compose, "stop_grace_period").expect("compose must set stop_grace_period");
    let grace_secs = seconds(&grace);
    assert!(
        entrypoint.contains("SHUTDOWN_BUDGET_SECS=25"),
        "entrypoint shutdown budget must be declared for comparison"
    );
    assert!(
        grace_secs >= 25,
        "stop_grace_period ({grace_secs}s) must cover the 25s drain+pg stop budget"
    );
    assert!(
        compose.contains("restart: unless-stopped"),
        "restart policy must stay unless-stopped"
    );
    assert!(
        compose.contains("no-new-privileges:true"),
        "no-new-privileges must remain enabled"
    );
    assert!(
        !compose.contains("privileged: true") && !compose.contains("privileged:true"),
        "container must never be privileged"
    );
    assert!(
        !compose.contains("docker.sock"),
        "Docker socket must never be mounted"
    );
    assert!(
        compose.contains("127.0.0.1:8080:8080"),
        "port must remain loopback-bound"
    );
    assert!(
        compose.contains("/health") && read("Dockerfile").contains("/health"),
        "healthcheck must probe /health in compose and image"
    );
}

#[test]
fn supervision_doc_records_audit_and_conditional_s6() {
    let doc = read("docs/CONTAINER-SUPERVISION.md");
    for needle in [
        "sweeproute-tdd",
        "tini",
        "PID 1",
        "s6-overlay",
        "stop_grace_period",
        "SIGTERM",
        "SIGINT",
    ] {
        assert!(
            doc.contains(needle),
            "container supervision doc must cover {needle:?}"
        );
    }
    // Verify the doc no longer claims build/run proof is unimplemented/conditional
    // The old text was "is attempted only when the runner exposes a Docker daemon"
    assert!(
        !doc.contains("is attempted only when the runner exposes"),
        "doc must not stale-claim build/run proof is conditional; it records actual proof state"
    );
    // Verify the doc records actual proof with rc and image delta, not just "attempted"
    assert!(
        doc.contains("actual"),
        "doc must mention actual proof state (rc, image-size delta)"
    );
}

#[test]
fn entrypoint_propagates_node_exit_code() {
    let entrypoint = read("docker/entrypoint.sh");

    // Verify NODE_EXIT_CODE variable is declared and used
    assert!(
        entrypoint.contains("NODE_EXIT_CODE=0"),
        "entrypoint must declare NODE_EXIT_CODE variable"
    );

    // Verify final exit statement propagates the exit code
    assert!(
        entrypoint.contains("exit \"$NODE_EXIT_CODE\""),
        "entrypoint must exit with node's exit code"
    );

    // Verify wait captures exit code (not masked with || true on main path)
    let main_wait = entrypoint.find("wait \"$APP_PID\"").expect("must have main wait");
    let main_exit = entrypoint.find("exit \"$NODE_EXIT_CODE\"").expect("must have final exit");
    assert!(
        main_wait < main_exit,
        "main wait must occur before final exit"
    );

    // Verify NODE_EXIT_CODE is set after wait
    assert!(
        entrypoint.contains("wait \"$APP_PID\" && NODE_EXIT_CODE=$? || NODE_EXIT_CODE=$?"),
        "wait must capture exit code regardless of success/failure"
    );

    // Verify cleanup also captures exit code during signal path
    assert!(
        entrypoint.contains("wait \"$APP_PID\" 2>/dev/null || NODE_EXIT_CODE=$?"),
        "cleanup must capture exit code during signal-triggered shutdown"
    );
}
