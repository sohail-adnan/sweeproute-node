//! N-A1 operator-initiated password reset tests (issue 416), split
//! out of the U1 account-cycle tests so each file stays under the
//! quality gate's line cap. The shared fixture, cookie client and
//! post helper are the `account_tests` ones — one harness, two files.

use reqwest::StatusCode;
use serde_json::{json, Value};
use sqlx::Row;
use uuid::Uuid;

use super::account_tests::{fixture, post, CookieClient, Fixture, EMAIL, NEW_PASSWORD, PASSWORD};
use crate::db::NodeDb;

// ---- N-A1: operator-initiated password reset (issue 416) ----
//
// The operator path reuses the one token machinery: an actor with
// the tenant `user:update` Casbin permission triggers a reset for a
// user in his own tenant, the token is revealed once in the trigger
// response (so recovery works with no mail configured), the
// target's sessions end at trigger time, and every step is audited.

const TARGET_EMAIL: &str = "target-u1@test.local";
const TARGET_PASSWORD: &str = "target-password-1";

/// Root setup plus one invited same-tenant target user. Returns the
/// root's cookie client (session live), the root's user id, the
/// tenant id and the target's user id.
async fn operator_fixture() -> (Fixture, CookieClient, Uuid, Uuid, Uuid) {
    let fx = fixture().await;
    let mut root = CookieClient::new();
    let (status, _) = post(
        &mut root,
        &fx.base,
        "/api/auth/setup",
        json!({
            "setupToken": "setup-test-token",
            "tenantName": "N-A1 Test Tenant",
            "mode": "hybrid",
            "email": EMAIL,
            "password": PASSWORD,
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, body) = post(
        &mut root,
        &fx.base,
        "/api/users",
        json!({ "email": TARGET_EMAIL, "password": TARGET_PASSWORD, "role": "viewer" }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let target_id: Uuid = body["userId"]
        .as_str()
        .expect("invited user id")
        .parse()
        .expect("uuid");
    let rows = sqlx::query("SELECT id, tenant_id FROM users WHERE email = $1")
        .bind(EMAIL)
        .fetch_all(fx.db.test_pool())
        .await
        .expect("root row");
    let root_id: Uuid = rows[0].get("id");
    let tenant_id: Uuid = rows[0].get("tenant_id");
    (fx, root, root_id, tenant_id, target_id)
}

fn reset_token_from_path(reset_path: &str) -> String {
    reset_path
        .strip_prefix("/forgot-password?token=")
        .expect("reset path carries the token")
        .to_string()
}

async fn trigger_operator_reset(
    root: &mut CookieClient,
    base: &str,
    user_id: Uuid,
) -> (StatusCode, Value) {
    post(
        root,
        base,
        &format!("/api/users/{user_id}/password-reset"),
        json!({}),
    )
    .await
}

#[tokio::test]
async fn operator_reset_cross_tenant_refused_and_audit_logged() {
    let (fx, mut root, root_id, tenant_id, _target_id) = operator_fixture().await;

    // A second tenant with its own user, created straight in the DB.
    let (other_tenant, _other_root) = fx
        .db
        .create_initial_setup(
            "Other Tenant",
            "operator",
            "0x3000000000000000000000000000000000000003",
            "other-root@test.local",
            "test-password-hash",
        )
        .await
        .expect("other tenant setup");
    let outsider_id = fx
        .db
        .create_user(
            other_tenant.id,
            "outsider@test.local",
            "test-password-hash",
            "viewer",
        )
        .await
        .expect("other tenant user");

    let (status, _) = trigger_operator_reset(&mut root, &fx.base, outsider_id).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // The refusal is audit-logged under the actor's tenant with the
    // actor and the cross-tenant target named.
    let rows = sqlx::query(
        "SELECT user_id, details FROM audit_logs \
         WHERE tenant_id = $1 AND action = 'auth.password_reset.operator_denied'",
    )
    .bind(tenant_id)
    .fetch_all(fx.db.test_pool())
    .await
    .expect("denied audit rows");
    assert_eq!(rows.len(), 1);
    let actor: Uuid = rows[0].get("user_id");
    assert_eq!(actor, root_id);
    let details: Value = rows[0].get("details");
    assert_eq!(details["targetUserId"], outsider_id.to_string());
    assert_eq!(details["reason"], "cross_tenant");

    // Nothing was issued for the outsider: no token row, no outbox row.
    let count: i64 =
        sqlx::query("SELECT COUNT(*) AS cnt FROM password_reset_tokens WHERE user_id = $1")
            .bind(outsider_id)
            .fetch_one(fx.db.test_pool())
            .await
            .expect("token count")
            .get("cnt");
    assert_eq!(count, 0);
    let count: i64 = sqlx::query(
        "SELECT COUNT(*) AS cnt FROM email_outbox WHERE recipient = 'outsider@test.local'",
    )
    .fetch_one(fx.db.test_pool())
    .await
    .expect("outbox count")
    .get("cnt");
    assert_eq!(count, 0);

    fx.cleanup();
}

#[tokio::test]
async fn operator_reset_token_single_use_and_expires_at_60_minutes() {
    let (fx, mut root, _root_id, _tenant_id, target_id) = operator_fixture().await;

    let (status, body) = trigger_operator_reset(&mut root, &fx.base, target_id).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["expiresMinutes"], 60);
    let token = reset_token_from_path(body["resetPath"].as_str().expect("reset path"));

    // The stored row lives exactly the 60-minute TTL.
    let row = sqlx::query(
        "SELECT (EXTRACT(EPOCH FROM (expires_at - created_at)) / 60)::float8 AS ttl_minutes \
         FROM password_reset_tokens WHERE user_id = $1",
    )
    .bind(target_id)
    .fetch_one(fx.db.test_pool())
    .await
    .expect("token row");
    let ttl_minutes: f64 = row.get("ttl_minutes");
    assert!((59.0..=61.0).contains(&ttl_minutes), "ttl {ttl_minutes}");

    // First completion succeeds; replaying the same token is refused.
    let mut anon = CookieClient::new();
    let (status, _) = post(
        &mut anon,
        &fx.base,
        "/api/auth/password-reset/complete",
        json!({ "token": token, "newPassword": NEW_PASSWORD }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = post(
        &mut anon,
        &fx.base,
        "/api/auth/password-reset/complete",
        json!({ "token": token, "newPassword": "third-password-3" }),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // A fresh token whose expiry has passed claims nothing.
    let (status, body) = trigger_operator_reset(&mut root, &fx.base, target_id).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let expired = reset_token_from_path(body["resetPath"].as_str().expect("reset path"));
    sqlx::query(
        "UPDATE password_reset_tokens SET expires_at = now() - interval '1 minute' \
         WHERE user_id = $1 AND used_at IS NULL",
    )
    .bind(target_id)
    .execute(fx.db.test_pool())
    .await
    .expect("age the token");
    let (status, _) = post(
        &mut anon,
        &fx.base,
        "/api/auth/password-reset/complete",
        json!({ "token": expired, "newPassword": "third-password-3" }),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    fx.cleanup();
}

#[tokio::test]
async fn operator_reset_revokes_sessions_at_trigger() {
    let (fx, mut root, _root_id, _tenant_id, target_id) = operator_fixture().await;

    // The target signs in and holds a live session.
    let mut target = CookieClient::new();
    let (status, _) = post(
        &mut target,
        &fx.base,
        "/api/auth/login",
        json!({ "email": TARGET_EMAIL, "password": TARGET_PASSWORD }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = post(&mut target, &fx.base, "/api/auth/refresh", json!({})).await;
    assert_eq!(status, StatusCode::OK);

    // The trigger alone — before any completion — ends the session.
    let (status, _) = trigger_operator_reset(&mut root, &fx.base, target_id).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = post(&mut target, &fx.base, "/api/auth/refresh", json!({})).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let row = sqlx::query(
        "SELECT revoke_reason FROM refresh_token_families \
         WHERE user_id = $1 AND revoked_at IS NOT NULL",
    )
    .bind(target_id)
    .fetch_one(fx.db.test_pool())
    .await
    .expect("revoked family");
    let reason: Option<String> = row.get("revoke_reason");
    assert_eq!(reason.as_deref(), Some("password_reset_operator"));

    fx.cleanup();
}

#[tokio::test]
async fn operator_reset_writes_audit_row_with_actor_and_target() {
    let (fx, mut root, root_id, tenant_id, target_id) = operator_fixture().await;

    let (status, _) = trigger_operator_reset(&mut root, &fx.base, target_id).await;
    assert_eq!(status, StatusCode::OK);

    let rows = sqlx::query(
        "SELECT user_id, details FROM audit_logs \
         WHERE tenant_id = $1 AND action = 'auth.password_reset.requested'",
    )
    .bind(tenant_id)
    .fetch_all(fx.db.test_pool())
    .await
    .expect("requested audit rows");
    // Exactly one row: the operator trigger. (The self-service flow
    // writes the same action with the user as its own actor; nobody
    // used it here.)
    assert_eq!(rows.len(), 1);
    let actor: Uuid = rows[0].get("user_id");
    assert_eq!(actor, root_id);
    let details: Value = rows[0].get("details");
    assert_eq!(details["targetUserId"], target_id.to_string());
    assert_eq!(details["email"], TARGET_EMAIL);
    assert_eq!(details["initiatedBy"], "operator");

    fx.cleanup();
}

#[tokio::test]
async fn operator_reset_reveal_once_second_reveal_refused_and_token_not_in_logs() {
    let (fx, mut root, _root_id, _tenant_id, target_id) = operator_fixture().await;

    let (status, body) = trigger_operator_reset(&mut root, &fx.base, target_id).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let first = reset_token_from_path(body["resetPath"].as_str().expect("reset path"));

    // No read surface hands the token out again: the user list (the
    // screen the operator is looking at) never carries it.
    let cookie = root
        .cookies
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("; ");
    let resp = root
        .inner
        .get(format!("{}/api/users", fx.base))
        .header(reqwest::header::COOKIE, cookie)
        .send()
        .await
        .expect("user list");
    assert_eq!(resp.status(), StatusCode::OK);
    let list_text = resp.text().await.expect("user list body");
    assert!(
        !list_text.contains(&first),
        "token must not reappear in reads"
    );

    // The only way to get another link is a fresh trigger, and it
    // supersedes the first: the once-revealed token is dead, never
    // re-revealed.
    let (status, body) = trigger_operator_reset(&mut root, &fx.base, target_id).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let second = reset_token_from_path(body["resetPath"].as_str().expect("reset path"));
    assert_ne!(first, second);
    let mut anon = CookieClient::new();
    let (status, _) = post(
        &mut anon,
        &fx.base,
        "/api/auth/password-reset/complete",
        json!({ "token": first, "newPassword": NEW_PASSWORD }),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // Neither token ever lands in the audit log (the node's written
    // record): the audit details name ids and emails only.
    let rows = sqlx::query("SELECT details::text AS d FROM audit_logs")
        .fetch_all(fx.db.test_pool())
        .await
        .expect("audit rows");
    assert!(!rows.is_empty());
    for row in &rows {
        let d: String = row.get("d");
        assert!(
            !d.contains(&first) && !d.contains(&second),
            "token in audit log"
        );
    }
    // And only the hash is stored.
    let row = sqlx::query(
        "SELECT token_hash FROM password_reset_tokens WHERE user_id = $1 AND used_at IS NULL",
    )
    .bind(target_id)
    .fetch_one(fx.db.test_pool())
    .await
    .expect("live token row");
    let stored: String = row.get("token_hash");
    assert_eq!(stored, crate::auth::sha256_hex(&second));
    assert_ne!(stored, second);

    fx.cleanup();
}

#[tokio::test]
async fn operator_reset_mail_configured_path_matches_self_service() {
    let (fx, mut root, _root_id, _tenant_id, target_id) = operator_fixture().await;

    // Self-service request queues the standard outbox row.
    let mut anon = CookieClient::new();
    let (status, _) = post(
        &mut anon,
        &fx.base,
        "/api/auth/password-reset/request",
        json!({ "email": TARGET_EMAIL }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let self_service = outbox_reset_params(&fx.db).await;

    // The operator trigger queues the same template with the same
    // param shape — one delivery path, unchanged.
    let (status, body) = trigger_operator_reset(&mut root, &fx.base, target_id).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let operator = outbox_reset_params(&fx.db).await;
    let mut self_keys: Vec<&str> = self_service
        .as_object()
        .expect("params object")
        .keys()
        .map(String::as_str)
        .collect();
    let mut op_keys: Vec<&str> = operator
        .as_object()
        .expect("params object")
        .keys()
        .map(String::as_str)
        .collect();
    self_keys.sort_unstable();
    op_keys.sort_unstable();
    assert_eq!(self_keys, op_keys);
    assert_eq!(operator["expiresMinutes"], "60");
    assert!(operator["resetPath"]
        .as_str()
        .expect("reset path")
        .starts_with("/forgot-password?token="));
    // The outbox token and the revealed token are the same one token.
    assert_eq!(
        operator["token"],
        reset_token_from_path(body["resetPath"].as_str().expect("reset path"))
    );

    fx.cleanup();
}

async fn outbox_reset_params(db: &NodeDb) -> Value {
    let rows = sqlx::query(
        "SELECT params FROM email_outbox WHERE template = 'password_reset' ORDER BY created_at DESC, id DESC LIMIT 1",
    )
    .fetch_all(db.test_pool())
    .await
    .expect("outbox rows");
    let row = rows.first().expect("a password_reset outbox row");
    row.get("params")
}

#[tokio::test]
async fn operator_reset_no_mail_path_completes_end_to_end() {
    // The fixture configures no SMTP at all: the outbox send would
    // fail EmailError::NotConfigured, so the revealed link is the
    // only delivery — and it is enough.
    let (fx, mut root, _root_id, _tenant_id, target_id) = operator_fixture().await;

    let (status, body) = trigger_operator_reset(&mut root, &fx.base, target_id).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let token = reset_token_from_path(body["resetPath"].as_str().expect("reset path"));

    let mut anon = CookieClient::new();
    let (status, _) = post(
        &mut anon,
        &fx.base,
        "/api/auth/password-reset/complete",
        json!({ "token": token, "newPassword": NEW_PASSWORD }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    // Old password dead, new password signs in.
    let (status, _) = post(
        &mut anon,
        &fx.base,
        "/api/auth/login",
        json!({ "email": TARGET_EMAIL, "password": TARGET_PASSWORD }),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = post(
        &mut anon,
        &fx.base,
        "/api/auth/login",
        json!({ "email": TARGET_EMAIL, "password": NEW_PASSWORD }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    fx.cleanup();
}
