//! Container supervision contract, proved by executing the real
//! `docker/supervision.sh` logic with a stub application and a stub
//! `stop_postgres`, not by matching strings in the entrypoint.
//! Static checks remain only where execution is impossible in a unit
//! test (Dockerfile/compose wiring, secret-handling lines).

use std::{
    fs,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn read(rel: &str) -> String {
    fs::read_to_string(root().join(rel)).unwrap_or_else(|_| panic!("{rel} must exist"))
}

fn temp_dir(name: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!(
        "sr-supervision-{name}-{}-{nanos}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn write_executable(path: &Path, body: &str) {
    fs::write(path, body).expect("write script");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).expect("chmod script");
    }
}

fn spawn_harness(dir: &Path, app_body: &str, env: &[(&str, &str)]) -> Child {
    let app = dir.join("stub-app.sh");
    write_executable(&app, app_body);
    let harness = dir.join("harness.sh");
    write_executable(
        &harness,
        &format!(
            "#!/usr/bin/env bash\nset -uo pipefail\n. {lib:?}\nstop_postgres() {{ echo pg-stop >> {log:?}; }}\nNODE_EXIT_CODE=0\nsupervise {app:?} || NODE_EXIT_CODE=$?\nexit \"$NODE_EXIT_CODE\"\n",
            lib = root().join("docker/supervision.sh"),
            log = dir.join("order.log"),
            app = app,
        ),
    );
    let mut cmd = Command::new("bash");
    cmd.arg(&harness)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .env_remove("NODE_DRAIN_SECS")
        .env_remove("PG_STOP_SECS");
    for (k, v) in env {
        cmd.env(k, v);
    }
    cmd.spawn().expect("spawn harness")
}

fn wait_for_file(path: &Path, timeout: Duration) {
    let start = Instant::now();
    while !path.exists() {
        assert!(
            start.elapsed() < timeout,
            "timed out waiting for {}",
            path.display()
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn wait_exit(child: &mut Child, timeout: Duration) -> i32 {
    let start = Instant::now();
    loop {
        if let Some(status) = child.try_wait().expect("try_wait") {
            return status.code().expect("harness exited by signal");
        }
        if start.elapsed() >= timeout {
            let _ = child.kill();
            panic!("harness did not exit within {timeout:?}");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn signal(child: &Child, sig: &str) {
    let ok = Command::new("kill")
        .args([&format!("-{sig}"), &child.id().to_string()])
        .status()
        .expect("kill command")
        .success();
    assert!(ok, "failed to send {sig} to harness");
}

fn order_log(dir: &Path) -> Vec<String> {
    fs::read_to_string(dir.join("order.log"))
        .unwrap_or_default()
        .lines()
        .map(str::to_string)
        .collect()
}

const GRACEFUL_APP: &str = "#!/usr/bin/env bash\n\
trap 'echo node-exit >> \"$ORDER_LOG\"; exit 0' TERM INT\n\
touch \"$READY_FILE\"\n\
while true; do sleep 0.05; done\n";

fn graceful(dir: &Path, sig: &str) {
    let ready = dir.join("ready");
    let mut child = spawn_harness(
        dir,
        GRACEFUL_APP,
        &[
            ("ORDER_LOG", dir.join("order.log").to_str().unwrap()),
            ("READY_FILE", ready.to_str().unwrap()),
            ("NODE_DRAIN_SECS", "5"),
            ("PG_STOP_SECS", "2"),
        ],
    );
    wait_for_file(&ready, Duration::from_secs(5));
    signal(&child, sig);
    assert_eq!(
        wait_exit(&mut child, Duration::from_secs(5)),
        0,
        "graceful {sig} drain must exit 0, not 128+signal"
    );
    assert_eq!(order_log(dir), ["node-exit", "pg-stop"]);
}

#[test]
fn sigterm_graceful_drain_exits_zero_not_143() {
    graceful(&temp_dir("sigterm"), "TERM");
}

#[test]
fn sigint_graceful_drain_exits_zero() {
    graceful(&temp_dir("sigint"), "INT");
}

#[test]
fn crash_exit_code_is_propagated_and_pg_still_stops() {
    let dir = temp_dir("crash");
    let mut child = spawn_harness(
        &dir,
        "#!/usr/bin/env bash\nexit 42\n",
        &[("NODE_DRAIN_SECS", "5"), ("PG_STOP_SECS", "2")],
    );
    assert_eq!(wait_exit(&mut child, Duration::from_secs(5)), 42);
    assert_eq!(order_log(&dir), ["pg-stop"]);
}

#[test]
fn clean_natural_exit_is_zero_and_pg_stops_once() {
    let dir = temp_dir("clean");
    let mut child = spawn_harness(
        &dir,
        "#!/usr/bin/env bash\nexit 0\n",
        &[("NODE_DRAIN_SECS", "5"), ("PG_STOP_SECS", "2")],
    );
    assert_eq!(wait_exit(&mut child, Duration::from_secs(5)), 0);
    assert_eq!(order_log(&dir), ["pg-stop"]);
}

#[test]
fn drain_timeout_sigkills_and_exits_137() {
    let dir = temp_dir("timeout");
    let ready = dir.join("ready");
    let app = format!(
        "#!/usr/bin/env bash\ntrap '' TERM INT\ntouch {:?}\nwhile true; do sleep 0.05; done\n",
        ready
    );
    let mut child = spawn_harness(
        &dir,
        &app,
        &[("NODE_DRAIN_SECS", "1"), ("PG_STOP_SECS", "2")],
    );
    wait_for_file(&ready, Duration::from_secs(5));
    let start = Instant::now();
    signal(&child, "TERM");
    assert_eq!(wait_exit(&mut child, Duration::from_secs(6)), 137);
    assert!(
        start.elapsed() < Duration::from_secs(4),
        "took {:?}",
        start.elapsed()
    );
    assert_eq!(order_log(&dir), ["pg-stop"]);
}

fn validate(env: &[(&str, &str)]) -> (bool, String) {
    let mut cmd = Command::new("bash");
    cmd.args([
        "-c",
        &format!(
            ". {:?} && validate_shutdown_budget && echo \"budget=$SHUTDOWN_BUDGET_SECS drain=$NODE_DRAIN_SECS pg=$PG_STOP_SECS\"",
            root().join("docker/supervision.sh")
        ),
    ])
    .env_remove("NODE_DRAIN_SECS")
    .env_remove("PG_STOP_SECS");
    for (k, v) in env {
        cmd.env(k, v);
    }
    let out = cmd.output().expect("run validate");
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).trim().to_string(),
    )
}

#[test]
fn env_drain_values_are_validated_and_budget_is_computed() {
    let (ok, out) = validate(&[]);
    assert!(ok, "defaults must validate");
    assert_eq!(out, "budget=25 drain=20 pg=5");
    let (ok, out) = validate(&[("NODE_DRAIN_SECS", "2"), ("PG_STOP_SECS", "3")]);
    assert!(ok);
    assert_eq!(
        out, "budget=5 drain=2 pg=3",
        "budget must be derived, not hardcoded"
    );
    assert!(validate(&[("NODE_DRAIN_SECS", "24"), ("PG_STOP_SECS", "5")]).0);
    assert!(!validate(&[("NODE_DRAIN_SECS", "25"), ("PG_STOP_SECS", "5")]).0);
    assert!(!validate(&[("NODE_DRAIN_SECS", "28"), ("PG_STOP_SECS", "28")]).0);
    for bad in [
        "abc",
        "-1",
        "0",
        "08",
        " 5",
        "5 ",
        "5.5",
        "+5",
        "99999999999999999999",
        "29",
        "1;id",
        "$(id)",
    ] {
        assert!(
            !validate(&[("NODE_DRAIN_SECS", bad)]).0,
            "NODE_DRAIN_SECS={bad:?} must be rejected"
        );
        assert!(
            !validate(&[("PG_STOP_SECS", bad)]).0,
            "PG_STOP_SECS={bad:?} must be rejected"
        );
    }
}

#[test]
fn computed_default_budget_fits_compose_grace_period() {
    let compose = read("docker-compose.yml");
    let grace: u64 = compose
        .lines()
        .find_map(|l| l.trim().strip_prefix("stop_grace_period:"))
        .expect("compose must set stop_grace_period")
        .trim()
        .trim_end_matches('s')
        .parse()
        .expect("stop_grace_period must be whole seconds");
    let (ok, out) = validate(&[]);
    assert!(ok);
    let budget: u64 = out
        .split_whitespace()
        .find_map(|kv| kv.strip_prefix("budget="))
        .expect("budget printed")
        .parse()
        .expect("budget numeric");
    assert!(
        budget < grace,
        "computed budget {budget}s must fit grace {grace}s"
    );
    assert!(validate(&[("NODE_DRAIN_SECS", "24"), ("PG_STOP_SECS", "5")]).0);
}

#[test]
fn image_and_compose_wiring_contract() {
    let dockerfile = read("Dockerfile");
    assert!(dockerfile.contains(
        "ENTRYPOINT [\"/usr/bin/tini\", \"--\", \"/usr/local/bin/sweeproute-entrypoint.sh\"]"
    ));
    assert!(
        dockerfile.contains("COPY docker/supervision.sh /usr/local/bin/sweeproute-supervision.sh")
    );
    assert!(dockerfile.contains("useradd --system --gid sweeproute"));
    assert!(!dockerfile.contains("s6-overlay"));
    assert!(!dockerfile.contains("docker.sock"));
    let entrypoint = read("docker/entrypoint.sh");
    assert!(entrypoint.contains("validate_shutdown_budget"));
    assert!(entrypoint.contains("supervise setpriv --reuid=sweeproute --regid=sweeproute --init-groups /usr/local/bin/sweeproute-node"));
    for line in [
        "if [ -L \"$SECRET_DIR\" ]; then echo \"SECRET_DIR is a symlink (fail-closed)\" >&2; exit 1; fi",
        "chmod 700 \"$SECRET_DIR\"",
        "openssl rand -hex 32 > \"$MASTER_KEY_FILE\"",
        "chmod 600 \"$MASTER_KEY_FILE\"",
        "openssl rand -hex 24 > \"$PG_PASS_FILE\"",
        "chmod 600 \"$PG_PASS_FILE\"",
        "openssl rand -hex 32 > \"$SESSION_FILE\"",
        "chmod 600 \"$SESSION_FILE\"",
        "chmod 700 \"$PG_DATA\"",
    ] {
        assert!(entrypoint.lines().any(|l| l.trim() == line), "secret line changed: {line}");
    }
    for forbidden in ["echo \"$PG_PASS\"", "echo \"$SESSION_SECRET\""] {
        assert!(!entrypoint.contains(forbidden));
    }
    let compose = read("docker-compose.yml");
    assert!(compose.contains("restart: unless-stopped"));
    assert!(compose.contains("no-new-privileges:true"));
    assert!(!compose.contains("privileged: true") && !compose.contains("privileged:true"));
    assert!(!compose.contains("docker.sock"));
    assert!(compose.contains("127.0.0.1:8080:8080"));
    assert!(compose.contains("/health") && dockerfile.contains("/health"));
}

#[test]
fn no_report_junk_in_repo_root() {
    assert!(
        !root().join("report.md").exists(),
        "report.md junk must not be committed"
    );
}
