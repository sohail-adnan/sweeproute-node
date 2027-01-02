//! N-UI1 analytics totals tests (issue #418).
//!
//! Scratch Postgres + real HTTP server, following the
//! amount_tests pattern. Two proofs:
//! 1. Reconciliation: for every range (7d, 30d, 90d, all) and
//!    both views (tenant-wide overview, per-merchant project),
//!    the Polars engine's totals served by GET /api/analytics/totals
//!    equal the SQL test oracle's totals to the unit, on fixtures
//!    covering zero rows, single rows and mixed paid/expired
//!    states.
//! 2. Tenant isolation: a merchant session reads only its own
//!    tenant's numbers, and naming another tenant's project id
//!    returns empty groups, never the other tenant's data.

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use reqwest::StatusCode;
use serde_json::Value;
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

use super::{start_test_server, test_state};
use crate::api::{RateLimiter, SENSITIVE_AUTH_MAX_ATTEMPTS, SENSITIVE_AUTH_WINDOW_SECS};
use crate::auth::{issue_session_token, SessionClaims};
use crate::db::NodeDb;

fn test_db_url() -> String {
    std::env::var("SWEEPROUTE_TEST_DATABASE_URL").expect(
        "SWEEPROUTE_TEST_DATABASE_URL must point at a scratch Postgres (CI service); \
         analytics tests must not silently skip",
    )
}

struct TenantFixture {
    tenant_id: Uuid,
    project_id: Uuid,
    token: String,
}

struct Fixture {
    db: NodeDb,
    base: String,
    server: tokio::task::JoinHandle<()>,
    secrets_dir: std::path::PathBuf,
    a: TenantFixture,
    b: TenantFixture,
    empty: TenantFixture,
}

impl Fixture {
    fn cleanup(self) {
        self.server.abort();
        let _ = std::fs::remove_dir_all(self.secrets_dir);
    }
}

async fn make_tenant(db: &NodeDb, session_secret: &[u8], label: &str) -> TenantFixture {
    let (tenant, root_row) = db
        .create_initial_setup(
            &format!("tenant-{label}"),
            "hybrid",
            "0x0000000000000000000000000000000000000000",
            &format!("root-{label}@test.local"),
            "test-password-hash",
        )
        .await
        .expect("create test tenant");
    let api_key = format!("sr_test_{}", Uuid::new_v4().simple());
    let project = db
        .create_project(
            tenant.id,
            &format!("{label} Project"),
            "0x1000000000000000000000000000000000000003",
            "merchant_absorbs",
            None,
            "secret://file/test-webhook-ref",
            "test-webhook-fingerprint",
            &crate::auth::sha256_hex(&api_key),
            0,
        )
        .await
        .expect("create test project");
    let family_id = db
        .create_refresh_family(
            tenant.id,
            root_row.id,
            &crate::auth::sha256_hex(&format!("refresh-{label}-{}", root_row.id)),
            1,
        )
        .await
        .expect("create session family");
    let token = issue_session_token(
        session_secret,
        &SessionClaims {
            user_id: root_row.id,
            tenant_id: tenant.id,
            email: format!("root-{label}@test.local"),
            role: "root".to_string(),
            family_id: Some(family_id),
            exp: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("system time")
                .as_secs()
                + 3600,
        },
    )
    .expect("session token");
    TenantFixture {
        tenant_id: tenant.id,
        project_id: project.id,
        token,
    }
}

async fn fixture() -> Fixture {
    let url = test_db_url();
    let suffix = format!("analytics_{}", Uuid::new_v4().simple());
    let db = NodeDb::connect_isolated_test_db(&url, &suffix).await;
    db.migrate().await.expect("migrate isolated test db");
    let session_secret: Vec<u8> = (0u8..32).map(|i| i.wrapping_add(17)).collect();
    let a = make_tenant(&db, &session_secret, "analytics-a").await;
    let b = make_tenant(&db, &session_secret, "analytics-b").await;
    let empty = make_tenant(&db, &session_secret, "analytics-empty").await;

    // Tenant A fixtures, ages chosen to separate every range:
    // 1d (in 7/30/90/all), 10d (in 30/90/all), 40d (in 90/all),
    // 100d (all only). States mix paid and expired and pending.
    let now = OffsetDateTime::now_utc();
    let seed: [(i64, &str, &str, &str, &str); 6] = [
        (1, "complete", "1000000", "10000", "11000"),
        (1, "expired", "2000000", "0", "0"),
        (10, "complete", "3000000", "30000", "31000"),
        (40, "complete", "4000000", "40000", "41000"),
        (100, "complete", "5000000", "50000", "51000"),
        (100, "pending", "6000000", "0", "0"),
    ];
    for (days_ago, status, expected, op, plat) in seed {
        db.insert_analytics_fixture_payment(
            a.project_id,
            status,
            expected,
            op,
            plat,
            now - Duration::days(days_ago),
        )
        .await
        .expect("seed tenant A payment");
    }
    // Tenant B: one large paid payment inside every range.
    db.insert_analytics_fixture_payment(
        b.project_id,
        "complete",
        "99000000",
        "990000",
        "990001",
        now - Duration::days(1),
    )
    .await
    .expect("seed tenant B payment");

    let (mut state, secrets_dir) = test_state(
        RateLimiter::new(1000, 60),
        RateLimiter::new(SENSITIVE_AUTH_MAX_ATTEMPTS, SENSITIVE_AUTH_WINDOW_SECS),
        session_secret,
    );
    let state_mut = Arc::get_mut(&mut state).expect("unique test state");
    state_mut.db = db.clone();
    let (base, server) = start_test_server(Arc::clone(&state)).await;
    Fixture {
        db,
        base,
        server,
        secrets_dir,
        a,
        b,
        empty,
    }
}

async fn get_totals(base: &str, token: &str, query: &str) -> (StatusCode, Value) {
    let resp = reqwest::Client::new()
        .get(format!("{base}/api/analytics/totals?{query}"))
        .bearer_auth(token)
        .send()
        .await
        .expect("analytics totals request");
    let status = resp.status();
    let body: Value = resp.json().await.expect("analytics totals json");
    (status, body)
}

/// The engine's served group for the single USDC token must equal
/// the SQL oracle tuple-for-tuple, to the unit.
fn assert_matches_oracle(body: &Value, oracle: &[crate::db::AnalyticsOracleRow]) {
    let groups = body["groups"].as_array().expect("groups array");
    assert_eq!(groups.len(), oracle.len(), "group count: {body}");
    for (group, o) in groups.iter().zip(oracle.iter()) {
        assert_eq!(group["tokenSymbol"], o.token_symbol);
        assert_eq!(group["tokenDecimals"], i32::from(o.token_decimals));
        assert_eq!(group["volume"], o.volume, "volume to the unit");
        assert_eq!(group["count"], o.n);
        assert_eq!(group["paidCount"], o.paid);
        assert_eq!(group["expiredCount"], o.expired);
        assert_eq!(
            group["operatorCommission"], o.op_fee,
            "operator commission to the unit"
        );
        assert_eq!(
            group["platformCommission"], o.plat_fee,
            "platform commission to the unit"
        );
    }
}

#[tokio::test]
async fn analytics_totals_reconcile_with_sql_oracle_for_every_range_and_view() {
    let fx = fixture().await;
    let now = OffsetDateTime::now_utc();
    for (range, days) in [
        ("7d", Some(7i64)),
        ("30d", Some(30)),
        ("90d", Some(90)),
        ("all", None),
    ] {
        let start = days.map(|d| now - Duration::days(d));
        // Overview view (tenant-wide).
        let oracle = fx
            .db
            .analytics_oracle_totals(fx.a.tenant_id, None, start)
            .await
            .expect("oracle overview");
        let (status, body) = get_totals(&fx.base, &fx.a.token, &format!("range={range}")).await;
        assert_eq!(status, StatusCode::OK, "overview {range}: {body}");
        assert_matches_oracle(&body, &oracle);
        // Per-merchant view (project-narrowed).
        let oracle_p = fx
            .db
            .analytics_oracle_totals(fx.a.tenant_id, Some(fx.a.project_id), start)
            .await
            .expect("oracle per-merchant");
        let (status, body) = get_totals(
            &fx.base,
            &fx.a.token,
            &format!("range={range}&projectId={}", fx.a.project_id),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "per-merchant {range}: {body}");
        assert_matches_oracle(&body, &oracle_p);
        assert_eq!(body["groups"][0]["projectId"], fx.a.project_id.to_string());
    }
    fx.cleanup();
}

#[tokio::test]
async fn analytics_totals_zero_rows_returns_empty_groups() {
    let fx = fixture().await;
    let (status, body) = get_totals(&fx.base, &fx.empty.token, "range=all").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["groups"].as_array().map(|g| g.len()), Some(0));
    fx.cleanup();
}

#[tokio::test]
async fn analytics_totals_tenant_isolation() {
    let fx = fixture().await;
    // Tenant B sees only its own single large payment.
    let (status, body) = get_totals(&fx.base, &fx.b.token, "range=all").await;
    assert_eq!(status, StatusCode::OK);
    let groups = body["groups"].as_array().expect("groups");
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0]["volume"], "99000000");
    assert_eq!(groups[0]["count"], 1);
    // Tenant B naming tenant A's project gets empty groups,
    // never tenant A's numbers.
    let (status, body) = get_totals(
        &fx.base,
        &fx.b.token,
        &format!("range=all&projectId={}", fx.a.project_id),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body["groups"].as_array().map(|g| g.len()),
        Some(0),
        "cross-tenant project id must leak nothing: {body}"
    );
    // Unauthenticated reads are refused.
    let resp = reqwest::Client::new()
        .get(format!("{}/api/analytics/totals?range=all", fx.base))
        .send()
        .await
        .expect("unauthenticated request");
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    fx.cleanup();
}

#[tokio::test]
async fn analytics_totals_unknown_range_is_refused() {
    let fx = fixture().await;
    let (status, _) = get_totals(&fx.base, &fx.a.token, "range=365d").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    fx.cleanup();
}
