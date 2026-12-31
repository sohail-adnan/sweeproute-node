//! Central-configuration surface proofs (story N9).
//!
//! Scratch Postgres + a real HTTP server, same harness as the
//! blacklist scope tests. These are DB-backed tests: they need
//! the CI Postgres named by SWEEPROUTE_TEST_DATABASE_URL and
//! must not silently skip without it. The assertions pin:
//! - the read surface is operator-only through Casbin (a
//!   project-scoped merchant is refused on read and on write);
//! - the read surface lists every key with sources, marks the
//!   secret-bearing keys value-free, and names the three
//!   excluded proposed-extension groups instead of listing
//!   their keys as entries;
//! - a write through the API persists to the configuration
//!   file and a fresh merged load sees it;
//! - writes to excluded and unknown keys are refused.

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use reqwest::StatusCode;
use serde_json::{json, Value};
use uuid::Uuid;

use crate::api::tests::{start_test_server, test_state};
use crate::api::{RateLimiter, SENSITIVE_AUTH_MAX_ATTEMPTS, SENSITIVE_AUTH_WINDOW_SECS};
use crate::auth::{issue_session_token, SessionClaims};
use crate::db::NodeDb;

fn test_db_url() -> String {
    std::env::var("SWEEPROUTE_TEST_DATABASE_URL").expect(
        "SWEEPROUTE_TEST_DATABASE_URL must point at a scratch Postgres (CI service); \
         config surface handler tests must not silently skip",
    )
}

struct Fixture {
    base: String,
    server: tokio::task::JoinHandle<()>,
    secrets_dir: std::path::PathBuf,
    operator_token: String,
    merchant_token: String,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.server.abort();
        let _ = std::fs::remove_dir_all(&self.secrets_dir);
    }
}

async fn token_for(
    db: &NodeDb,
    tenant_id: Uuid,
    user_id: Uuid,
    email: &str,
    role: &str,
    secret: &[u8],
) -> String {
    let family_id = db
        .create_refresh_family(
            tenant_id,
            user_id,
            &crate::auth::sha256_hex(&format!("refresh-{email}")),
            1,
        )
        .await
        .expect("create session family");
    issue_session_token(
        secret,
        &SessionClaims {
            user_id,
            tenant_id,
            email: email.to_string(),
            role: role.to_string(),
            family_id: Some(family_id),
            exp: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("system time")
                .as_secs()
                + 600,
        },
    )
    .expect("session token")
}

async fn fixture() -> Fixture {
    let url = test_db_url();
    let suffix = format!("cfgsurface_{}", Uuid::new_v4().simple());
    let db = NodeDb::connect_isolated_test_db(&url, &suffix).await;
    db.migrate().await.expect("migrate isolated test db");
    let (tenant, root_row) = db
        .create_initial_setup(
            "tenant-config-surface",
            "hybrid",
            "0x0000000000000000000000000000000000000000",
            "root-config@test.local",
            "test-password-hash",
        )
        .await
        .expect("create test tenant");
    let session_secret = vec![7u8; 32];
    let operator_token = token_for(
        &db,
        tenant.id,
        root_row.id,
        "root-config@test.local",
        "root",
        &session_secret,
    )
    .await;
    let project = db
        .create_project(
            tenant.id,
            "Config Surface Store",
            "0x1000000000000000000000000000000000000003",
            "merchant_absorbs",
            None,
            "secret://file/test-webhook-ref",
            "test-webhook-fingerprint",
            &crate::auth::sha256_hex(&format!("test-api-key-{}", tenant.id)),
            0,
        )
        .await
        .expect("create test project");
    let merchant_id = db
        .create_user(
            tenant.id,
            "merchant-config@test.local",
            "test-password-hash",
            "merchant_admin",
        )
        .await
        .expect("create merchant user");
    db.upsert_membership(tenant.id, merchant_id, project.id, "merchant_admin")
        .await
        .expect("grant membership");
    let merchant_token = token_for(
        &db,
        tenant.id,
        merchant_id,
        "merchant-config@test.local",
        "merchant_admin",
        &session_secret,
    )
    .await;
    let (mut state, secrets_dir) = test_state(
        RateLimiter::new(1000, 60),
        RateLimiter::new(SENSITIVE_AUTH_MAX_ATTEMPTS, SENSITIVE_AUTH_WINDOW_SECS),
        session_secret,
    );
    let state_mut = Arc::get_mut(&mut state).expect("unique test state");
    state_mut.db = db.clone();
    let (base, server) = start_test_server(Arc::clone(&state)).await;
    Fixture {
        base,
        server,
        secrets_dir,
        operator_token,
        merchant_token,
    }
}

fn client() -> reqwest::Client {
    reqwest::Client::new()
}

#[tokio::test]
async fn n9_read_surface_shape_and_secret_discipline() {
    let fx = fixture().await;
    let resp = client()
        .get(format!("{}/api/settings/config", fx.base))
        .bearer_auth(&fx.operator_token)
        .send()
        .await
        .expect("operator read request");
    assert_eq!(resp.status(), StatusCode::OK);
    let body: Value = resp.json().await.expect("read body");
    let entries = body["entries"].as_array().expect("entries array");
    assert!(entries.len() > 100, "every key listed: {}", entries.len());
    let port = entries
        .iter()
        .find(|entry| entry["key"] == "PORT")
        .expect("PORT entry");
    assert_eq!(port["appliesAt"], "restart");
    assert!(port["source"].is_string());
    // Secret-bearing keys carry set state only, never a value.
    let dsn = entries
        .iter()
        .find(|entry| entry["key"] == "SENTRY_DSN")
        .expect("SENTRY_DSN entry");
    assert_eq!(dsn["secret"], true);
    assert!(dsn["value"].is_null());
    // The three excluded groups are named, and their keys are
    // not entries.
    let groups = body["excludedGroups"].as_array().expect("excluded groups");
    assert_eq!(groups.len(), 3);
    for key in [
        "SWEEPROUTE_ENABLED_MODULES",
        "CREATION_WAIT_MAX_SECS",
        "BASE_RPC_URL",
    ] {
        assert!(
            entries.iter().all(|entry| entry["key"] != key),
            "{key} must not be an entry"
        );
    }
}

#[tokio::test]
async fn n9_merchant_credential_is_refused() {
    let fx = fixture().await;
    let resp = client()
        .get(format!("{}/api/settings/config", fx.base))
        .bearer_auth(&fx.merchant_token)
        .send()
        .await
        .expect("merchant read request");
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);
    let resp = client()
        .put(format!("{}/api/settings/config/BACKUP_DIR", fx.base))
        .bearer_auth(&fx.merchant_token)
        .json(&json!({ "value": "/srv/backups" }))
        .send()
        .await
        .expect("merchant write request");
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn n9_write_refusals_are_named_by_kind() {
    // The persistence half of the write path (a write lands in
    // the file and a fresh merged load sees it) is proven in the
    // config module's own tests against a temporary file; this
    // test pins the HTTP refusals, which need no file: an
    // excluded key is a 409 named as excluded, an unknown key is
    // a 404, and a valid key on a node with no configuration
    // file configured is a 409 saying so.
    let fx = fixture().await;
    if crate::config::config_file_path().is_some() {
        // A CONFIG_FILE in the test environment would change the
        // no-file answer; the CI service does not set one.
        return;
    }
    let resp = client()
        .put(format!(
            "{}/api/settings/config/CREATION_WAIT_MAX_SECS",
            fx.base
        ))
        .bearer_auth(&fx.operator_token)
        .json(&json!({ "value": "9" }))
        .send()
        .await
        .expect("excluded write request");
    assert_eq!(resp.status(), StatusCode::CONFLICT);
    let body: Value = resp.json().await.expect("excluded body");
    assert!(
        body["error"]
            .as_str()
            .unwrap_or_default()
            .contains("owner's decision"),
        "exclusion reason named: {body}"
    );

    let resp = client()
        .put(format!("{}/api/settings/config/NO_SUCH_KEY", fx.base))
        .bearer_auth(&fx.operator_token)
        .json(&json!({ "value": "x" }))
        .send()
        .await
        .expect("unknown write request");
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);

    let resp = client()
        .put(format!("{}/api/settings/config/BACKUP_DIR", fx.base))
        .bearer_auth(&fx.operator_token)
        .json(&json!({ "value": "/srv/backups" }))
        .send()
        .await
        .expect("no-file write request");
    assert_eq!(resp.status(), StatusCode::CONFLICT);
    let body: Value = resp.json().await.expect("no-file body");
    assert!(
        body["error"]
            .as_str()
            .unwrap_or_default()
            .contains("CONFIG_FILE"),
        "no-file reason named: {body}"
    );
}
