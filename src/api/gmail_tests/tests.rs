//! Gmail bank-alert channel handler tests (feature
//! `fiat-gmail`).
//!
//! Scratch Postgres plus a stubbed Google: the OAuth token
//! and profile endpoints are a local mock server, so the full
//! connect -> callback -> status -> disconnect path runs for
//! real over HTTP with no Google account. The assertions pin
//! the design rules: the consent URL asks for gmail.readonly
//! and nothing else, token values live only in the secret
//! provider (the database and every response carry references
//! and fingerprints only), the state nonce is single-use, a
//! grant with the wrong scope is refused, merchant
//! connections live in the merchant's project scope, and
//! disconnect deletes the token values.

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine;
use reqwest::StatusCode;
use secrecy::{ExposeSecret, SecretString};
use uuid::Uuid;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::{start_test_server, test_state};
use crate::api::{RateLimiter, SENSITIVE_AUTH_MAX_ATTEMPTS, SENSITIVE_AUTH_WINDOW_SECS};
use crate::auth::{issue_session_token, SessionClaims};
use crate::db::NodeDb;

fn test_db_url() -> String {
    std::env::var("SWEEPROUTE_TEST_DATABASE_URL").expect(
        "SWEEPROUTE_TEST_DATABASE_URL must point at a scratch Postgres (CI service); \
         gmail handler tests must not silently skip",
    )
}

struct Fixture {
    base: String,
    server: tokio::task::JoinHandle<()>,
    // Kept alive for the whole test: dropping the mock
    // server would shut down the stubbed Google endpoints.
    _google: MockServer,
    secrets_dir: std::path::PathBuf,
    state: Arc<crate::api::NodeState>,
    db: NodeDb,
    tenant_id: Uuid,
    operator_token: String,
    merchant_token: String,
    outsider_token: String,
    project_id: Uuid,
}

impl Fixture {
    fn cleanup(self) {
        self.server.abort();
        let _ = std::fs::remove_dir_all(self.secrets_dir);
    }
}

async fn session_token(
    db: &NodeDb,
    tenant_id: Uuid,
    user_id: Uuid,
    email: &str,
    role: &str,
    session_secret: &[u8],
) -> String {
    let family_id = db
        .create_refresh_family(
            tenant_id,
            user_id,
            &crate::auth::sha256_hex(&format!("refresh-{email}-{user_id}")),
            1,
        )
        .await
        .expect("create session family");
    issue_session_token(
        session_secret,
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

/// Build a fixture whose stubbed Google grants `token_scope`.
async fn fixture(token_scope: &str) -> Fixture {
    let url = test_db_url();
    let suffix = format!("gmail_{}", Uuid::new_v4().simple());
    let db = NodeDb::connect_isolated_test_db(&url, &suffix).await;
    db.migrate().await.expect("migrate isolated test db");
    let (tenant, _root) = db
        .create_initial_setup(
            "tenant-gmail",
            "hybrid",
            "0x0000000000000000000000000000000000000000",
            "setup-gmail@test.local",
            "test-password-hash",
        )
        .await
        .expect("create test tenant");
    let operator_id = db
        .create_user(
            tenant.id,
            "root-gmail@test.local",
            "test-password-hash",
            "root",
        )
        .await
        .expect("create operator user");
    let merchant_id = db
        .create_user(
            tenant.id,
            "merchant-gmail@test.local",
            "test-password-hash",
            "merchant_admin",
        )
        .await
        .expect("create merchant user");
    let outsider_id = db
        .create_user(
            tenant.id,
            "outsider-gmail@test.local",
            "test-password-hash",
            "merchant_admin",
        )
        .await
        .expect("create outsider user");
    let project = db
        .create_project(
            tenant.id,
            "gmail-shop",
            "0x1000000000000000000000000000000000000003",
            "merchant_absorbs",
            None,
            "secret://file/test-webhook-ref",
            "test-webhook-fingerprint",
            &crate::auth::sha256_hex(&format!("test-api-key-gmail-{}", tenant.id)),
            0,
        )
        .await
        .expect("create test project");
    sqlx::query(
        "INSERT INTO user_project_memberships (tenant_id, user_id, project_id, role)
         VALUES ($1,$2,$3,'merchant_admin')",
    )
    .bind(tenant.id)
    .bind(merchant_id)
    .bind(project.id)
    .execute(db.test_pool())
    .await
    .expect("grant merchant membership");

    // Stubbed Google: token grant, profile, revoke.
    let google = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "access_token": "access-token-1",
            "refresh_token": "refresh-token-1",
            "expires_in": 3600,
            "scope": token_scope,
            "token_type": "Bearer",
        })))
        .mount(&google)
        .await;
    Mock::given(method("GET"))
        .and(path("/gmail/v1/users/me/profile"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "emailAddress": "bank-alerts@gmail.com",
            "messagesTotal": 3,
            "threadsTotal": 3,
            "historyId": 4242,
        })))
        .mount(&google)
        .await;
    Mock::given(method("POST"))
        .and(path("/revoke"))
        .respond_with(ResponseTemplate::new(200))
        .mount(&google)
        .await;

    let session_secret: Vec<u8> = (0u8..32).map(|i| i.wrapping_add(31)).collect();
    let (mut state, secrets_dir) = test_state(
        RateLimiter::new(1000, 60),
        RateLimiter::new(SENSITIVE_AUTH_MAX_ATTEMPTS, SENSITIVE_AUTH_WINDOW_SECS),
        session_secret.clone(),
    );
    let state_mut = Arc::get_mut(&mut state).expect("unique test state");
    state_mut.db = db.clone();
    let (client_secret_ref, _fingerprint) = state_mut
        .secrets
        .put(
            "gmail-test-client-secret",
            &SecretString::from("test-client-secret".to_string()),
        )
        .expect("store test client secret");
    state_mut.gmail = Some(crate::fiat_gmail::GmailAppConfig {
        client_id: "test-client-id".to_string(),
        client_secret_ref: client_secret_ref.as_str().to_string(),
        redirect_uri: "http://127.0.0.1/api/fiat/gmail/callback".to_string(),
        api_base_url: Some(google.uri()),
        token_base_url: Some(google.uri()),
    });
    let operator_token = session_token(
        &db,
        tenant.id,
        operator_id,
        "root-gmail@test.local",
        "root",
        &session_secret,
    )
    .await;
    let merchant_token = session_token(
        &db,
        tenant.id,
        merchant_id,
        "merchant-gmail@test.local",
        "merchant_admin",
        &session_secret,
    )
    .await;
    let outsider_token = session_token(
        &db,
        tenant.id,
        outsider_id,
        "outsider-gmail@test.local",
        "merchant_admin",
        &session_secret,
    )
    .await;
    let (base, server) = start_test_server(Arc::clone(&state)).await;
    Fixture {
        base,
        server,
        _google: google,
        secrets_dir,
        state,
        db,
        tenant_id: tenant.id,
        operator_token,
        merchant_token,
        outsider_token,
        project_id: project.id,
    }
}

fn client() -> reqwest::Client {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .expect("test client")
}

fn state_param(authorize_url: &str) -> String {
    authorize_url
        .split("state=")
        .nth(1)
        .expect("authorize url carries a state")
        .split('&')
        .next()
        .expect("state value")
        .to_string()
}

#[tokio::test]
async fn gmail_operator_connect_callback_disconnect_flow() {
    let fx = fixture("https://www.googleapis.com/auth/gmail.readonly").await;
    let http = client();

    // Connect: the consent URL asks for the one read-only
    // scope, offline access and an S256 PKCE challenge.
    let connect = http
        .post(format!("{}/api/fiat/gmail/connect", fx.base))
        .bearer_auth(&fx.operator_token)
        .send()
        .await
        .expect("connect");
    assert_eq!(connect.status(), StatusCode::OK);
    let connect_body: serde_json::Value = connect.json().await.expect("connect json");
    let authorize_url = connect_body["authorizeUrl"]
        .as_str()
        .expect("authorize url")
        .to_string();
    assert!(authorize_url.contains("gmail.readonly"));
    assert!(authorize_url.contains("access_type=offline"));
    assert!(authorize_url.contains("code_challenge_method=S256"));
    assert!(!authorize_url.contains("gmail.send"));
    let nonce = state_param(&authorize_url);

    // Callback: stubbed grant + profile land the connection.
    let callback = http
        .get(format!(
            "{}/api/fiat/gmail/callback?code=test-code&state={nonce}",
            fx.base
        ))
        .send()
        .await
        .expect("callback");
    assert_eq!(callback.status(), StatusCode::SEE_OTHER);
    assert_eq!(
        callback
            .headers()
            .get("location")
            .expect("location")
            .to_str()
            .expect("location str"),
        "/#gmail"
    );

    // The nonce is single-use: replaying the callback fails.
    let replay = http
        .get(format!(
            "{}/api/fiat/gmail/callback?code=test-code&state={nonce}",
            fx.base
        ))
        .send()
        .await
        .expect("callback replay");
    assert_eq!(replay.status(), StatusCode::UNAUTHORIZED);

    // Status: connected, and no token material anywhere in
    // the response.
    let status = http
        .get(format!("{}/api/fiat/gmail/connection", fx.base))
        .bearer_auth(&fx.operator_token)
        .send()
        .await
        .expect("connection status");
    assert_eq!(status.status(), StatusCode::OK);
    let status_text = status.text().await.expect("status text");
    assert!(
        !status_text.contains("secret://"),
        "no secret references leak: {status_text}"
    );
    assert!(!status_text.contains("access-token-1"));
    let status_body: serde_json::Value = serde_json::from_str(&status_text).expect("status json");
    let connection = &status_body["connection"];
    assert_eq!(connection["emailAddress"], "bank-alerts@gmail.com");
    assert_eq!(connection["status"], "connected");
    assert_eq!(connection["accountScope"], "operator");
    let connection_id = connection["id"]
        .as_str()
        .expect("connection id")
        .to_string();

    // The database holds references only; the values resolve
    // through the secret provider.
    let record = fx
        .db
        .get_gmail_connection(fx.tenant_id, None)
        .await
        .expect("read connection")
        .expect("connection row");
    let access_ref = record.access_token_ref.clone().expect("access ref stored");
    assert!(access_ref.starts_with("secret://"));
    let parsed = crate::secrets::SecretRef::parse(&access_ref).expect("access ref parses");
    let value = fx
        .state
        .secrets
        .get(&parsed)
        .expect("access token resolves");
    assert_eq!(value.expose_secret(), "access-token-1");

    // Oversight lists the connection.
    let list = http
        .get(format!("{}/api/fiat/gmail/connections", fx.base))
        .bearer_auth(&fx.operator_token)
        .send()
        .await
        .expect("connections list");
    assert_eq!(list.status(), StatusCode::OK);
    let list_body: serde_json::Value = list.json().await.expect("list json");
    assert_eq!(
        list_body["connections"]
            .as_array()
            .expect("list array")
            .len(),
        1
    );

    // Disconnect: the row is marked, the references dropped
    // and the token values deleted from the secret provider.
    let disconnect = http
        .post(format!("{}/api/fiat/gmail/disconnect", fx.base))
        .bearer_auth(&fx.operator_token)
        .json(&serde_json::json!({ "id": connection_id }))
        .send()
        .await
        .expect("disconnect");
    assert_eq!(disconnect.status(), StatusCode::OK);
    let after = fx
        .db
        .get_gmail_connection(fx.tenant_id, None)
        .await
        .expect("read connection after disconnect")
        .expect("connection row remains");
    assert_eq!(after.status, "disconnected");
    assert!(after.access_token_ref.is_none());
    assert!(
        fx.state.secrets.get(&parsed).is_err(),
        "token value deleted"
    );

    let gone = http
        .get(format!("{}/api/fiat/gmail/connection", fx.base))
        .bearer_auth(&fx.operator_token)
        .send()
        .await
        .expect("connection after disconnect");
    assert_eq!(gone.status(), StatusCode::NOT_FOUND);
    fx.cleanup();
}

#[tokio::test]
async fn gmail_merchant_project_scope_flow_and_isolation() {
    let fx = fixture("https://www.googleapis.com/auth/gmail.readonly").await;
    let http = client();
    let project = fx.project_id;

    // A merchant with no membership in the project is refused.
    let refused = http
        .post(format!(
            "{}/api/projects/{project}/fiat/gmail/connect",
            fx.base
        ))
        .bearer_auth(&fx.outsider_token)
        .send()
        .await
        .expect("outsider connect");
    assert_eq!(refused.status(), StatusCode::FORBIDDEN);

    // A merchant cannot use the operator-scope route.
    let refused_operator = http
        .post(format!("{}/api/fiat/gmail/connect", fx.base))
        .bearer_auth(&fx.merchant_token)
        .send()
        .await
        .expect("merchant on operator route");
    assert_eq!(refused_operator.status(), StatusCode::FORBIDDEN);

    // The member merchant connects inside his project scope.
    let connect = http
        .post(format!(
            "{}/api/projects/{project}/fiat/gmail/connect",
            fx.base
        ))
        .bearer_auth(&fx.merchant_token)
        .send()
        .await
        .expect("merchant connect");
    assert_eq!(connect.status(), StatusCode::OK);
    let connect_body: serde_json::Value = connect.json().await.expect("connect json");
    let nonce = state_param(
        connect_body["authorizeUrl"]
            .as_str()
            .expect("authorize url"),
    );
    let callback = http
        .get(format!(
            "{}/api/fiat/gmail/callback?code=test-code&state={nonce}",
            fx.base
        ))
        .send()
        .await
        .expect("merchant callback");
    assert_eq!(callback.status(), StatusCode::SEE_OTHER);

    let status = http
        .get(format!(
            "{}/api/projects/{project}/fiat/gmail/connection",
            fx.base
        ))
        .bearer_auth(&fx.merchant_token)
        .send()
        .await
        .expect("merchant connection status");
    assert_eq!(status.status(), StatusCode::OK);
    let status_body: serde_json::Value = status.json().await.expect("status json");
    assert_eq!(status_body["connection"]["accountScope"], "merchant");
    assert_eq!(
        status_body["connection"]["projectId"],
        serde_json::json!(project.to_string())
    );

    // The scopes are separate: the operator has no connection
    // of his own, and the merchant's connection does not show
    // in the operator scope.
    let operator_status = http
        .get(format!("{}/api/fiat/gmail/connection", fx.base))
        .bearer_auth(&fx.operator_token)
        .send()
        .await
        .expect("operator connection status");
    assert_eq!(operator_status.status(), StatusCode::NOT_FOUND);

    // The operator's oversight sees the merchant connection
    // (health fields only).
    let list = http
        .get(format!("{}/api/fiat/gmail/connections", fx.base))
        .bearer_auth(&fx.operator_token)
        .send()
        .await
        .expect("oversight list");
    let list_body: serde_json::Value = list.json().await.expect("list json");
    assert_eq!(
        list_body["connections"]
            .as_array()
            .expect("list array")
            .len(),
        1
    );
    assert_eq!(list_body["connections"][0]["accountScope"], "merchant");
    fx.cleanup();
}

#[tokio::test]
async fn gmail_allowlist_update_validates_and_canonicalises() {
    let fx = fixture("https://www.googleapis.com/auth/gmail.readonly").await;
    let http = client();
    let connect = http
        .post(format!("{}/api/fiat/gmail/connect", fx.base))
        .bearer_auth(&fx.operator_token)
        .send()
        .await
        .expect("connect");
    let connect_body: serde_json::Value = connect.json().await.expect("connect json");
    let nonce = state_param(
        connect_body["authorizeUrl"]
            .as_str()
            .expect("authorize url"),
    );
    let callback = http
        .get(format!(
            "{}/api/fiat/gmail/callback?code=test-code&state={nonce}",
            fx.base
        ))
        .send()
        .await
        .expect("callback");
    assert_eq!(callback.status(), StatusCode::SEE_OTHER);

    // A malformed entry is refused, not silently dropped.
    let invalid = http
        .put(format!("{}/api/fiat/gmail/allowlist", fx.base))
        .bearer_auth(&fx.operator_token)
        .json(&serde_json::json!({
            "allowlist": [{ "sender": "not-an-address", "dkimDomain": "hdfcbank.com" }]
        }))
        .send()
        .await
        .expect("invalid allowlist");
    assert_eq!(invalid.status(), StatusCode::UNPROCESSABLE_ENTITY);

    // A valid entry is stored in canonical (lowercase) form.
    let updated = http
        .put(format!("{}/api/fiat/gmail/allowlist", fx.base))
        .bearer_auth(&fx.operator_token)
        .json(&serde_json::json!({
            "allowlist": [{ "sender": "Alerts@HDFCBank.com", "dkimDomain": "HDFCBank.com" }]
        }))
        .send()
        .await
        .expect("update allowlist");
    assert_eq!(updated.status(), StatusCode::OK);
    let updated_body: serde_json::Value = updated.json().await.expect("updated json");
    assert_eq!(
        updated_body["connection"]["allowlist"],
        serde_json::json!([{ "sender": "alerts@hdfcbank.com", "dkimDomain": "hdfcbank.com" }])
    );

    // The merchant-scope route does not exist for the
    // operator's own connection: configuring a merchant's
    // allowlist is the merchant's job alone. The member
    // merchant has no connection yet, so his own update
    // reads 404, and the outsider is refused at the gate.
    let merchant_update = http
        .put(format!(
            "{}/api/projects/{}/fiat/gmail/allowlist",
            fx.base, fx.project_id
        ))
        .bearer_auth(&fx.merchant_token)
        .json(&serde_json::json!({
            "allowlist": [{ "sender": "alerts@hdfcbank.com", "dkimDomain": "hdfcbank.com" }]
        }))
        .send()
        .await
        .expect("merchant allowlist without connection");
    assert_eq!(merchant_update.status(), StatusCode::NOT_FOUND);
    let outsider_update = http
        .put(format!(
            "{}/api/projects/{}/fiat/gmail/allowlist",
            fx.base, fx.project_id
        ))
        .bearer_auth(&fx.outsider_token)
        .json(&serde_json::json!({
            "allowlist": [{ "sender": "alerts@hdfcbank.com", "dkimDomain": "hdfcbank.com" }]
        }))
        .send()
        .await
        .expect("outsider allowlist");
    assert_eq!(outsider_update.status(), StatusCode::FORBIDDEN);
    fx.cleanup();
}

/// FAULT ISOLATION (clause C41.E4): one full poll-all cycle
/// services every connected connection independently. The
/// merchant connection seeded here is broken (expired access
/// token, refresh reference dangling in the secret provider)
/// and is the OLDER connection, so the cycle reaches it
/// first; its failure is recorded on its own row (status
/// `broken`, error set) and the operator's healthy
/// connection is still polled to completion afterwards.
#[tokio::test]
async fn poll_all_continues_after_one_connection_breaks() {
    let fx = fixture("https://www.googleapis.com/auth/gmail.readonly").await;

    // The stubbed Google also serves the healthy mailbox:
    // one verified HDFC alert.
    let eml = "Authentication-Results: mx.google.com; \
        spf=pass smtp.mailfrom=hdfcbank.com; dkim=pass header.d=hdfcbank.com\r\n\
        From: HDFC Bank <alerts@hdfcbank.com>\r\n\
        Subject: Payment received\r\n\
        Content-Type: text/plain; charset=utf-8\r\n\r\n\
        You received INR 1,000.00 from TEST PAYER. UTR: HDFC123456789012\r\n";
    let encoded = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(eml.as_bytes());
    Mock::given(method("GET"))
        .and(path("/gmail/v1/users/me/messages"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "messages": [{ "id": "m1" }],
            "resultSizeEstimate": 1,
        })))
        .mount(&fx._google)
        .await;
    Mock::given(method("GET"))
        .and(path("/gmail/v1/users/me/messages/m1"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(serde_json::json!({ "raw": encoded })),
        )
        .mount(&fx._google)
        .await;

    // The broken merchant connection, seeded first and
    // backdated so the poll cycle reaches it before the
    // healthy one.
    let broken = fx
        .db
        .upsert_gmail_connection(
            fx.tenant_id,
            Some(fx.project_id),
            "broken-merchant@gmail.com",
            "secret://file/gmail-broken-access-token",
            "broken-access-fingerprint",
            Some((
                "secret://file/gmail-broken-refresh-token",
                "broken-refresh-fingerprint",
            )),
            Some(-10),
        )
        .await
        .expect("seed broken connection");
    sqlx::query(
        "UPDATE fiat_mail_connections SET created_at = now() - interval '1 hour' WHERE id = $1",
    )
    .bind(broken.id)
    .execute(fx.db.test_pool())
    .await
    .expect("backdate broken connection");

    // The healthy operator connection: real token values in
    // the secret provider, references on the row, allowlist
    // configured.
    let (access_ref, access_fp) = fx
        .state
        .secrets
        .put(
            "gmail-healthy-access-token",
            &SecretString::from("access-token-1".to_string()),
        )
        .expect("store healthy access token");
    let (refresh_ref, refresh_fp) = fx
        .state
        .secrets
        .put(
            "gmail-healthy-refresh-token",
            &SecretString::from("refresh-token-1".to_string()),
        )
        .expect("store healthy refresh token");
    let healthy = fx
        .db
        .upsert_gmail_connection(
            fx.tenant_id,
            None,
            "bank-alerts@gmail.com",
            access_ref.as_str(),
            &access_fp,
            Some((refresh_ref.as_str(), &refresh_fp)),
            Some(3600),
        )
        .await
        .expect("seed healthy connection");
    fx.db
        .update_gmail_allowlist(
            fx.tenant_id,
            None,
            &serde_json::json!([
                { "sender": "alerts@hdfcbank.com", "dkimDomain": "hdfcbank.com" }
            ]),
        )
        .await
        .expect("set healthy allowlist")
        .expect("healthy connection updated");

    let app = fx.state.gmail.clone().expect("gmail app configured");
    let source = crate::fiat_gmail::client::GmailClient::new(app.api_base()).expect("gmail client");
    crate::fiat_gmail::poller::poll_all(&fx.state, &source).await;

    // The failure is visible on the broken connection's own
    // row, and only there.
    let broken_after = fx
        .db
        .get_gmail_connection(fx.tenant_id, Some(fx.project_id))
        .await
        .expect("read broken connection")
        .expect("broken row");
    assert_eq!(broken_after.status, "broken");
    assert!(
        broken_after
            .last_error
            .as_deref()
            .is_some_and(|error| error.contains("refresh")),
        "the failure reason is recorded: {:?}",
        broken_after.last_error
    );

    // The healthy connection was polled to completion after
    // the failure: watermark advanced, alert recorded, no
    // error.
    let healthy_after = fx
        .db
        .get_gmail_connection(fx.tenant_id, None)
        .await
        .expect("read healthy connection")
        .expect("healthy row");
    assert_eq!(healthy_after.status, "connected");
    assert_eq!(healthy_after.history_id.as_deref(), Some("4242"));
    assert!(healthy_after.last_error.is_none());
    let alerts = fx
        .db
        .list_gmail_alerts(healthy.id, 10)
        .await
        .expect("healthy alerts");
    assert_eq!(alerts.len(), 1);
    assert_eq!(alerts[0].verdict, "verified");
    fx.cleanup();
}

#[tokio::test]
async fn gmail_callback_with_wrong_scope_grant_is_refused() {
    let fx = fixture("openid profile").await;
    let http = client();
    let connect = http
        .post(format!("{}/api/fiat/gmail/connect", fx.base))
        .bearer_auth(&fx.operator_token)
        .send()
        .await
        .expect("connect");
    let connect_body: serde_json::Value = connect.json().await.expect("connect json");
    let nonce = state_param(
        connect_body["authorizeUrl"]
            .as_str()
            .expect("authorize url"),
    );
    let callback = http
        .get(format!(
            "{}/api/fiat/gmail/callback?code=test-code&state={nonce}",
            fx.base
        ))
        .send()
        .await
        .expect("callback");
    assert_eq!(callback.status(), StatusCode::BAD_GATEWAY);
    let record = fx
        .db
        .get_gmail_connection(fx.tenant_id, None)
        .await
        .expect("read connection");
    assert!(record.is_none(), "a wrong-scope grant stores nothing");
    fx.cleanup();
}
