//! Story U1 account-cycle tests: the four account screens bind the
//! ONE session system — the custom HMAC access token plus rotating
//! refresh family (src/api/session.rs + src/api/account.rs). The
//! parallel axum-login/tower-sessions system was retired by U1 (it
//! was default-off, refused every TOTP account and had no setup or
//! reset routes), so these tests prove the full cycle on the system
//! that remains: setup (sign up), logout, login, TOTP step-up,
//! forgot-password request + complete, login with the new password,
//! and honest refusal of wrong credentials, wrong/replayed reset
//! codes and pre-reset sessions.

use std::sync::Arc;

use reqwest::StatusCode;
use serde_json::{json, Value};
use sqlx::Row;
use uuid::Uuid;

use super::{start_test_server, test_state};
use crate::api::{RateLimiter, SENSITIVE_AUTH_WINDOW_SECS};
use crate::db::NodeDb;

fn test_db_url() -> String {
    std::env::var("SWEEPROUTE_TEST_DATABASE_URL").expect(
        "SWEEPROUTE_TEST_DATABASE_URL must point at a scratch Postgres (CI service); \
         U1 account tests must not silently skip",
    )
}

pub(super) const EMAIL: &str = "root-u1@test.local";
pub(super) const PASSWORD: &str = "first-password-1";
pub(super) const NEW_PASSWORD: &str = "second-password-2";

pub(super) struct Fixture {
    pub(super) db: NodeDb,
    pub(super) base: String,
    server: tokio::task::JoinHandle<()>,
    secrets_dir: std::path::PathBuf,
}

impl Fixture {
    pub(super) fn cleanup(self) {
        self.server.abort();
        let _ = std::fs::remove_dir_all(self.secrets_dir);
    }
}

pub(super) async fn fixture() -> Fixture {
    let url = test_db_url();
    let suffix = format!("u1_accounts_{}", Uuid::new_v4().simple());
    let db = NodeDb::connect_isolated_test_db(&url, &suffix).await;
    db.migrate().await.expect("migrate isolated test db");
    let (mut state, secrets_dir) = test_state(
        RateLimiter::new(1000, 60),
        // Generous sensitive-auth budget: the cycle deliberately
        // makes many failed attempts from one process.
        RateLimiter::new(1000, SENSITIVE_AUTH_WINDOW_SECS),
        vec![7; 32],
    );
    let state_mut = Arc::get_mut(&mut state).expect("unique test state");
    state_mut.db = db.clone();
    let (base, server) = start_test_server(Arc::clone(&state)).await;
    Fixture {
        db,
        base,
        server,
        secrets_dir,
    }
}

/// Minimal cookie jar: the crate's reqwest build has no cookie
/// store feature, so the test carries Set-Cookie pairs by hand —
/// the same discipline the browser applies (name=value per cookie,
/// cleared when the server sends an empty value).
#[derive(Default)]
pub(super) struct CookieClient {
    pub(super) inner: reqwest::Client,
    pub(super) cookies: std::collections::HashMap<String, String>,
}

impl CookieClient {
    pub(super) fn new() -> Self {
        Self {
            inner: reqwest::Client::new(),
            cookies: std::collections::HashMap::new(),
        }
    }

    pub(super) async fn post(
        &mut self,
        base: &str,
        path: &str,
        body: Value,
    ) -> (StatusCode, Value) {
        let cookie = self
            .cookies
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join("; ");
        let mut req = self.inner.post(format!("{base}{path}")).json(&body);
        if !cookie.is_empty() {
            req = req.header(reqwest::header::COOKIE, cookie);
        }
        let resp = req.send().await.expect("request");
        let status = resp.status();
        for value in resp.headers().get_all(reqwest::header::SET_COOKIE) {
            if let Ok(text) = value.to_str()
                && let Some((pair, _)) = text.split_once(';')
                && let Some((name, val)) = pair.trim().split_once('=')
            {
                if val.is_empty() {
                    self.cookies.remove(name);
                } else {
                    self.cookies.insert(name.to_string(), val.to_string());
                }
            }
        }
        let value = resp.json().await.unwrap_or(Value::Null);
        (status, value)
    }
}

pub(super) async fn post(
    client: &mut CookieClient,
    base: &str,
    path: &str,
    body: Value,
) -> (StatusCode, Value) {
    client.post(base, path, body).await
}

/// The reset token is read from the email outbox row the request
/// queued — exactly where the mail job would take it from. The test
/// never sees it anywhere else, mirroring the real flow.
async fn outbox_reset_token(db: &NodeDb) -> String {
    let rows = sqlx::query(
        "SELECT params FROM email_outbox WHERE template = 'password_reset' ORDER BY created_at DESC LIMIT 1",
    )
    .fetch_all(db.test_pool())
    .await
    .expect("outbox rows");
    let row = rows.first().expect("a password_reset outbox row");
    let params: Value = row.get("params");
    params["token"]
        .as_str()
        .expect("reset token in outbox params")
        .to_string()
}

#[tokio::test]
async fn full_account_cycle_on_the_one_session_system() {
    let fx = fixture().await;
    let mut client = CookieClient::new();

    // Sign up: the first-account setup flow creates the root account
    // and starts a session.
    let (status, _) = post(
        &mut client,
        &fx.base,
        "/api/auth/setup",
        json!({
            "setupToken": "setup-test-token",
            "tenantName": "U1 Test Tenant",
            "mode": "hybrid",
            "email": EMAIL,
            "password": PASSWORD,
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);

    // The session the setup started is live.
    let (status, body) = post(&mut client, &fx.base, "/api/auth/refresh", json!({})).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["user"]["email"], EMAIL);

    // Logout ends the session family: refresh afterwards is refused.
    let (status, _) = post(&mut client, &fx.base, "/api/auth/logout", json!({})).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = post(&mut client, &fx.base, "/api/auth/refresh", json!({})).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // Wrong credentials are refused with the generic 401.
    let (status, body) = post(
        &mut client,
        &fx.base,
        "/api/auth/login",
        json!({ "email": EMAIL, "password": "not-the-password" }),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["error"], "invalid credentials");

    // Login with the right password works.
    let (status, _) = post(
        &mut client,
        &fx.base,
        "/api/auth/login",
        json!({ "email": EMAIL, "password": PASSWORD }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    // Forgot password for an unknown email answers the same generic
    // 200 and queues nothing (no account enumeration).
    let (status, unknown_body) = post(
        &mut client,
        &fx.base,
        "/api/auth/password-reset/request",
        json!({ "email": "nobody@test.local" }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, known_body) = post(
        &mut client,
        &fx.base,
        "/api/auth/password-reset/request",
        json!({ "email": EMAIL }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(unknown_body["message"], known_body["message"]);
    let token = outbox_reset_token(&fx.db).await;
    assert_eq!(token.len(), 64, "reset token is 32 random bytes as hex");

    // A too-short new password is refused BEFORE the token is
    // claimed, so the same code can be resubmitted after fixing it.
    let (status, _) = post(
        &mut client,
        &fx.base,
        "/api/auth/password-reset/complete",
        json!({ "token": token, "newPassword": "short" }),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // A wrong code is refused.
    let (status, _) = post(
        &mut client,
        &fx.base,
        "/api/auth/password-reset/complete",
        json!({ "token": "0".repeat(64), "newPassword": NEW_PASSWORD }),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // The real code completes the reset.
    let (status, _) = post(
        &mut client,
        &fx.base,
        "/api/auth/password-reset/complete",
        json!({ "token": token, "newPassword": NEW_PASSWORD }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    // Replaying the same code is refused: it was claimed atomically.
    let (status, _) = post(
        &mut client,
        &fx.base,
        "/api/auth/password-reset/complete",
        json!({ "token": token, "newPassword": "third-password-3" }),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // The reset ended every session: the pre-reset refresh cookie
    // no longer rotates.
    let (status, _) = post(&mut client, &fx.base, "/api/auth/refresh", json!({})).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // The old password is dead; the new one signs in.
    let (status, _) = post(
        &mut client,
        &fx.base,
        "/api/auth/login",
        json!({ "email": EMAIL, "password": PASSWORD }),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = post(
        &mut client,
        &fx.base,
        "/api/auth/login",
        json!({ "email": EMAIL, "password": NEW_PASSWORD }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    fx.cleanup();
}

#[tokio::test]
async fn totp_step_up_is_required_where_enabled() {
    let fx = fixture().await;
    let mut client = CookieClient::new();
    let (status, _) = post(
        &mut client,
        &fx.base,
        "/api/auth/setup",
        json!({
            "setupToken": "setup-test-token",
            "tenantName": "U1 TOTP Tenant",
            "mode": "hybrid",
            "email": EMAIL,
            "password": PASSWORD,
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);

    // Enrol TOTP through the real routes, then verify with a code
    // generated from the enrolment secret.
    let (status, body) = post(
        &mut client,
        &fx.base,
        "/api/auth/totp/setup",
        json!({ "password": PASSWORD }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let base32 = body["base32Secret"].as_str().expect("base32 secret");
    let secret = totp_rs::Secret::Encoded(base32.to_string())
        .to_bytes()
        .expect("decode enrolment secret");
    let totp = totp_rs::TOTP::new_unchecked(
        totp_rs::Algorithm::SHA1,
        6,
        1,
        30,
        secret,
        Some("SweepRoute".to_string()),
        EMAIL.to_string(),
    );
    let code = totp.generate_current().expect("current TOTP code");
    let (status, body) = post(
        &mut client,
        &fx.base,
        "/api/auth/totp/verify",
        json!({ "code": code }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["totpEnabled"], true);

    let (status, _) = post(&mut client, &fx.base, "/api/auth/logout", json!({})).await;
    assert_eq!(status, StatusCode::OK);

    // Password alone no longer signs in: the one-time code is a
    // required step-up on this account, and a wrong code is refused.
    let (status, _) = post(
        &mut client,
        &fx.base,
        "/api/auth/login",
        json!({ "email": EMAIL, "password": PASSWORD }),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = post(
        &mut client,
        &fx.base,
        "/api/auth/login",
        json!({ "email": EMAIL, "password": PASSWORD, "totpCode": "000000" }),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // Password plus a fresh code signs in. The enrolment verify
    // claimed the current step, so the login code is the NEXT
    // step's — the login verifier accepts the adjacent step and
    // the step claim makes it strictly newer than the used one,
    // exactly what a real authenticator shows 30 seconds later.
    let next_step_time = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("system time")
        .as_secs()
        + 30;
    let code = totp.generate(next_step_time);
    let (status, body) = post(
        &mut client,
        &fx.base,
        "/api/auth/login",
        json!({ "email": EMAIL, "password": PASSWORD, "totpCode": code }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["user"]["totpEnabled"], true);

    fx.cleanup();
}

#[tokio::test]
async fn retired_library_session_routes_are_gone() {
    let fx = fixture().await;
    let client = reqwest::Client::new();
    for path in [
        "/api/auth/library-login",
        "/api/auth/library-session",
        "/api/auth/library-logout",
    ] {
        let resp = client
            .post(format!("{}{path}", fx.base))
            .json(&json!({}))
            .send()
            .await
            .expect("request");
        assert_eq!(
            resp.status(),
            StatusCode::NOT_FOUND,
            "{path} must be retired"
        );
    }
    fx.cleanup();
}
