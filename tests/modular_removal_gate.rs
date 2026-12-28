//! Modular removal gate: watcher/sweeper/webhook code must leave the
//! binary when its Cargo feature is off (not only routes/workers), and
//! backup/alerts must be real modules with code, not registry stubs.
//! The feature matrix in CI proves each combination compiles; this
//! gate proves the code is actually gated.

use std::{fs, path::PathBuf};

fn read(rel: &str) -> String {
    fs::read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(rel))
        .unwrap_or_else(|_| panic!("{rel} must exist"))
}

#[test]
fn modular_watcher_sweeper_webhook_code_is_feature_gated() {
    let main = read("src/main.rs");
    for module in ["watcher", "sweeper", "webhooks", "backup", "alerts", "jobs"] {
        let feature = if module == "webhooks" {
            "webhook"
        } else {
            module
        };
        assert!(
            main.contains(&format!("#[cfg(feature = \"{feature}\")]\nmod {module};")),
            "src/main.rs must cfg-gate mod {module} behind feature {feature}"
        );
    }
    let api = read("src/api.rs");
    assert!(
        api.contains("#[cfg(feature = \"webhook\")]"),
        "webhook routes/handlers must be feature-gated in api.rs"
    );
    assert!(
        api.contains("#[cfg(feature = \"sweeper\")]"),
        "sweep routes/handlers must be feature-gated in api.rs"
    );
    assert!(
        !api.contains("crate::watcher::"),
        "core API must not depend on the watcher module"
    );
    let db = read("src/db.rs");
    assert!(
        db.contains("#[cfg(feature = \"sweeper\")]"),
        "db sweep layer must be feature-gated"
    );
    assert!(
        db.contains("#[cfg(feature = \"webhook\")]"),
        "db webhook layer must be feature-gated"
    );
}

#[test]
fn modular_backup_and_alerts_are_real_modules() {
    let backup = read("src/backup.rs");
    assert!(backup.contains("pub fn backup_status"), "backup status fn");
    assert!(backup.contains("run_backup_loop"), "backup worker");
    let alerts = read("src/alerts.rs");
    assert!(
        alerts.contains("pub fn evaluate_alerts"),
        "alert evaluation"
    );
    assert!(alerts.contains("run_alerts_loop"), "alerts worker");
    let registry = read("crates/sweeproute-modules/src/lib.rs");
    assert!(
        registry.contains("\"/api/backup/status\""),
        "backup route registered"
    );
    assert!(
        registry.contains("\"/api/alerts\""),
        "alerts route registered"
    );
    let effects = read("crates/sweeproute-modules/src/effects.rs");
    assert!(
        effects.contains("\"src/backup.rs\""),
        "backup adapter declared"
    );
    assert!(
        effects.contains("\"src/alerts.rs\""),
        "alerts adapter declared"
    );
}
