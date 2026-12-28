//! Handler/DB authorization tests, written first against the current
//! role-only handlers so the cross-merchant defect fails red for the
//! right reason (the forbidden request currently succeeds).

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use reqwest::StatusCode;
use serde_json::json;
use uuid::Uuid;

use super::{start_test_server, test_state};
use crate::api::{RateLimiter, SENSITIVE_AUTH_MAX_ATTEMPTS, SENSITIVE_AUTH_WINDOW_SECS};
use crate::auth::{issue_session_token, SessionClaims};
use crate::db::NodeDb;

fn test_db_url() -> String {
    std::env::var("SWEEPROUTE_TEST_DATABASE_URL").expect(
        "SWEEPROUTE_TEST_DATABASE_URL must point at a scratch Postgres (CI service); \
         RBAC handler tests must not silently skip",
    )
}

async fn isolated_db(tag: &str) -> NodeDb {
    let url = test_db_url();
    let suffix = format!("{tag}_{}", Uuid::new_v4().simple());
    let db = NodeDb::connect_isolated_test_db(&url, &suffix).await;
    db.migrate().await.expect("migrate isolated test db");
    db
}

async fn grant_membership(
    db: &NodeDb,
    tenant_id: Uuid,
    user_id: Uuid,
    project_id: Uuid,
    role: &str,
) {
    // The base commit has no membership table; ignoring that setup error
    // lets the base handler run and fail the assertion below for the real
    // reason (cross-merchant success), instead of failing setup.
    let _ = sqlx::query(
        "INSERT INTO user_project_memberships (tenant_id, user_id, project_id, role)
         VALUES ($1,$2,$3,$4)
         ON CONFLICT (tenant_id, user_id, project_id)
         DO UPDATE SET role = EXCLUDED.role",
    )
    .bind(tenant_id)
    .bind(user_id)
    .bind(project_id)
    .bind(role)
    .execute(db.test_pool())
    .await;
}

async fn create_project(db: &NodeDb, tenant_id: Uuid, name: &str) -> Uuid {
    db.create_project(
        tenant_id,
        name,
        "0x1000000000000000000000000000000000000003",
        "merchant_absorbs",
        None,
        "secret://file/test-webhook-ref",
        "test-webhook-fingerprint",
        &crate::auth::sha256_hex(&format!("test-api-key-{name}-{tenant_id}")),
        0,
    )
    .await
    .expect("create test project")
    .id
}

struct Fixture {
    db: NodeDb,
    base: String,
    server: tokio::task::JoinHandle<()>,
    secrets_dir: std::path::PathBuf,
    token: String,
    tenant_id: Uuid,
    project_a: Uuid,
    project_b: Uuid,
}

impl Fixture {
    fn cleanup(self) {
        self.server.abort();
        let _ = std::fs::remove_dir_all(self.secrets_dir);
    }
}

async fn fixture(role: &str, membership_role: Option<&str>) -> Fixture {
    let tag = format!("rbac_{role}");
    let db = isolated_db(&tag).await;
    let (tenant, _root) = db
        .create_initial_setup(
            &format!("tenant-{role}"),
            "hybrid",
            "0x0000000000000000000000000000000000000000",
            &format!("root-{role}@test.local"),
            "test-password-hash",
        )
        .await
        .expect("create test tenant");
    let user_id = db
        .create_user(
            tenant.id,
            &format!("{role}@test.local"),
            "test-password-hash",
            role,
        )
        .await
        .expect("create test user");
    let project_a = create_project(&db, tenant.id, "Project A").await;
    let project_b = create_project(&db, tenant.id, "Project B").await;
    if let Some(membership_role) = membership_role {
        grant_membership(&db, tenant.id, user_id, project_a, membership_role).await;
    }
    let family_id = db
        .create_refresh_family(
            tenant.id,
            user_id,
            &crate::auth::sha256_hex(&format!("refresh-{role}-{user_id}")),
            1,
        )
        .await
        .expect("create session family");
    let session_secret = b"rbac-handler-test-session-secret-32-bytes".to_vec();
    let token = issue_session_token(
        &session_secret,
        &SessionClaims {
            user_id,
            tenant_id: tenant.id,
            email: format!("{role}@test.local"),
            role: role.to_string(),
            family_id: Some(family_id),
            exp: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("system time")
                .as_secs()
                + 600,
        },
    )
    .expect("session token");
    let (mut state, secrets_dir) = test_state(
        RateLimiter::new(1000, 60),
        RateLimiter::new(SENSITIVE_AUTH_MAX_ATTEMPTS, SENSITIVE_AUTH_WINDOW_SECS),
        session_secret,
    );
    let state_mut = Arc::get_mut(&mut state).expect("unique test state");
    state_mut.db = db.clone();
    state_mut.factories.insert(
        84532,
        sweeproute_core::evm::parse_address("0x1000000000000000000000000000000000000001")
            .expect("factory address"),
    );
    let (base, server) = start_test_server(Arc::clone(&state)).await;
    Fixture {
        db,
        base,
        server,
        secrets_dir,
        token,
        tenant_id: tenant.id,
        project_a,
        project_b,
    }
}

fn client() -> reqwest::Client {
    reqwest::Client::new()
}

async fn create_invoice(fx: &Fixture, project_id: Uuid, order_id: &str) -> StatusCode {
    client()
        .post(format!("{}/api/payments", fx.base))
        .bearer_auth(&fx.token)
        .json(&json!({
            "projectId": project_id,
            "chainId": 84532,
            "orderId": order_id,
            "baseAmount": "100000000",
            "expiresMinutes": 30
        }))
        .send()
        .await
        .expect("invoice request")
        .status()
}

#[tokio::test]
async fn merchant_admin_member_of_a_disables_a_ok() {
    let fx = fixture("merchant_admin", Some("merchant_admin")).await;
    let status = client()
        .post(format!("{}/api/projects/{}/disable", fx.base, fx.project_a))
        .bearer_auth(&fx.token)
        .send()
        .await
        .expect("disable request")
        .status();
    assert_eq!(status, StatusCode::OK);
    fx.cleanup();
}

#[tokio::test]
async fn merchant_admin_member_of_a_cannot_disable_other_project_b() {
    let fx = fixture("merchant_admin", Some("merchant_admin")).await;
    let response = client()
        .post(format!("{}/api/projects/{}/disable", fx.base, fx.project_b))
        .bearer_auth(&fx.token)
        .send()
        .await
        .expect("disable request");
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    let project_b = fx
        .db
        .get_project(fx.tenant_id, fx.project_b)
        .await
        .expect("read project b")
        .expect("project b exists");
    assert!(
        project_b.disabled_at.is_none(),
        "project B must stay active"
    );
    fx.cleanup();
}

#[tokio::test]
async fn merchant_admin_member_of_a_cannot_rotate_other_project_b_api_key() {
    let fx = fixture("merchant_admin", Some("merchant_admin")).await;
    let status = client()
        .post(format!(
            "{}/api/projects/{}/api-key/rotate",
            fx.base, fx.project_b
        ))
        .bearer_auth(&fx.token)
        .send()
        .await
        .expect("rotate request")
        .status();
    assert_eq!(status, StatusCode::FORBIDDEN);
    fx.cleanup();
}

#[tokio::test]
async fn merchant_admin_member_of_a_cannot_create_invoice_for_other_project_b() {
    let fx = fixture("merchant_admin", Some("merchant_admin")).await;
    let status = create_invoice(&fx, fx.project_b, "cross-merchant-b").await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    fx.cleanup();
}

#[tokio::test]
async fn merchant_admin_with_no_membership_is_denied_all_project_actions() {
    let fx = fixture("merchant_admin", None).await;
    let disable = client()
        .post(format!("{}/api/projects/{}/disable", fx.base, fx.project_a))
        .bearer_auth(&fx.token)
        .send()
        .await
        .expect("disable request")
        .status();
    assert_eq!(disable, StatusCode::FORBIDDEN, "no-membership disable");
    let rotate = client()
        .post(format!(
            "{}/api/projects/{}/api-key/rotate",
            fx.base, fx.project_a
        ))
        .bearer_auth(&fx.token)
        .send()
        .await
        .expect("rotate request")
        .status();
    assert_eq!(rotate, StatusCode::FORBIDDEN, "no-membership rotate");
    let invoice = create_invoice(&fx, fx.project_a, "no-membership-a").await;
    assert_eq!(invoice, StatusCode::FORBIDDEN, "no-membership invoice");
    fx.cleanup();
}

#[tokio::test]
async fn merchant_admin_list_projects_hides_unbound_other_project() {
    let fx = fixture("merchant_admin", Some("merchant_admin")).await;
    let response = client()
        .get(format!("{}/api/projects", fx.base))
        .bearer_auth(&fx.token)
        .send()
        .await
        .expect("list request");
    assert_eq!(response.status(), StatusCode::OK);
    let body: serde_json::Value = response.json().await.expect("list body");
    let ids: Vec<&str> = body["projects"]
        .as_array()
        .expect("projects array")
        .iter()
        .filter_map(|p| p["id"].as_str())
        .collect();
    let expected = fx.project_a.to_string();
    assert_eq!(ids, vec![expected.as_str()]);
    fx.cleanup();
}

#[tokio::test]
async fn operator_admin_disables_any_project_in_tenant_ok() {
    let fx = fixture("operator_admin", None).await;
    for project_id in [fx.project_a, fx.project_b] {
        let status = client()
            .post(format!("{}/api/projects/{project_id}/disable", fx.base))
            .bearer_auth(&fx.token)
            .send()
            .await
            .expect("disable request")
            .status();
        assert_eq!(status, StatusCode::OK);
    }
    fx.cleanup();
}

#[tokio::test]
async fn operator_admin_cannot_disable_other_tenant_project() {
    let fx = fixture("operator_admin", None).await;
    let (other_tenant, _) = fx
        .db
        .create_initial_setup(
            "other-tenant",
            "hybrid",
            "0x0000000000000000000000000000000000000000",
            "other-root@test.local",
            "test-password-hash",
        )
        .await
        .expect("create other tenant");
    let other_project = create_project(&fx.db, other_tenant.id, "Other Tenant Project").await;
    let status = client()
        .post(format!("{}/api/projects/{other_project}/disable", fx.base))
        .bearer_auth(&fx.token)
        .send()
        .await
        .expect("disable request")
        .status();
    assert_eq!(status, StatusCode::NOT_FOUND);
    fx.cleanup();
}

#[tokio::test]
async fn project_lead_creates_invoice_in_own_project_ok() {
    let fx = fixture("project_lead", Some("project_lead")).await;
    let status = create_invoice(&fx, fx.project_a, "project-lead-own").await;
    assert_eq!(status, StatusCode::CREATED);
    fx.cleanup();
}

#[tokio::test]
async fn project_lead_cannot_rotate_api_key() {
    let fx = fixture("project_lead", Some("project_lead")).await;
    let status = client()
        .post(format!(
            "{}/api/projects/{}/api-key/rotate",
            fx.base, fx.project_a
        ))
        .bearer_auth(&fx.token)
        .send()
        .await
        .expect("rotate request")
        .status();
    assert_eq!(status, StatusCode::FORBIDDEN);
    fx.cleanup();
}

#[tokio::test]
async fn viewer_write_is_denied() {
    let fx = fixture("viewer", Some("viewer")).await;
    let disable = client()
        .post(format!("{}/api/projects/{}/disable", fx.base, fx.project_a))
        .bearer_auth(&fx.token)
        .send()
        .await
        .expect("disable request")
        .status();
    assert_eq!(disable, StatusCode::FORBIDDEN, "viewer disable");
    let rotate = client()
        .post(format!(
            "{}/api/projects/{}/api-key/rotate",
            fx.base, fx.project_a
        ))
        .bearer_auth(&fx.token)
        .send()
        .await
        .expect("rotate request")
        .status();
    assert_eq!(rotate, StatusCode::FORBIDDEN, "viewer rotate");
    let invoice = create_invoice(&fx, fx.project_a, "viewer-invoice").await;
    assert_eq!(invoice, StatusCode::FORBIDDEN, "viewer invoice");
    fx.cleanup();
}
