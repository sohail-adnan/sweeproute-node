//! Jobs tests, including the issue 405 DB-backed regression proof
//! against a real PostgreSQL database (`SWEEPROUTE_TEST_DATABASE_URL`,
//! CI Postgres service; fails closed when unset).

use super::*;

#[cfg(feature = "email-outbox")]
#[test]
fn email_job_payload_is_stable_json() {
    let json = serde_json::to_string(&NodeJob::SendEmailOutbox).expect("serialize");
    assert_eq!(json, r#"{"kind":"send_email_outbox"}"#);
    let back: NodeJob = serde_json::from_str(&json).expect("deserialize");
    assert_eq!(back, NodeJob::SendEmailOutbox);
}

#[test]
fn job_payload_is_stable_json() {
    let json = serde_json::to_string(&NodeJob::ExpireStalePayments).expect("serialize");
    assert_eq!(json, r#"{"kind":"expire_stale_payments"}"#);
    let back: NodeJob = serde_json::from_str(&json).expect("deserialize");
    assert_eq!(back, NodeJob::ExpireStalePayments);
    // Unknown kinds fail closed instead of being silently dropped.
    assert!(serde_json::from_str::<NodeJob>(r#"{"kind":"webhook_delivery"}"#).is_err());
}

/// Issue 405 regression proof, DB-backed following the repo's
/// isolated-database pattern (see `NodeDb::connect_isolated_test_db`
/// and the watcher C9 test): the node's own sqlx migrator and
/// apalis's sqlx migrator must coexist in one database. Fails
/// closed when `SWEEPROUTE_TEST_DATABASE_URL` is unset — a
/// silently skipped proof is not proof (the CI jobs-feature
/// job provides a Postgres service and sets the variable).
#[tokio::test]
async fn jobs_schema_setup_coexists_with_node_migrations() {
    let url = std::env::var("SWEEPROUTE_TEST_DATABASE_URL").expect(
        "SWEEPROUTE_TEST_DATABASE_URL must point at a scratch Postgres (CI service); \
         the issue 405 regression proof must not silently skip",
    );
    let db_name = url
        .split('?')
        .next()
        .and_then(|u| u.rsplit('/').next())
        .unwrap_or_default();
    assert!(
        db_name.contains("test"),
        "SWEEPROUTE_TEST_DATABASE_URL database name must contain 'test' (got '{db_name}')"
    );
    let db = NodeDb::connect_isolated_test_db(&url, "jobs405").await;

    // The node's own migrator runs first, exactly as in main:
    // versions 1, 2, 3... land in public._sqlx_migrations.
    db.migrate().await.expect("node migrations must apply");

    // Apalis setup on the dedicated jobs pool must not trip
    // over that history, and must be idempotent.
    let jobs_pool = build_jobs_pool(&db.pool());
    setup_jobs_schema(&jobs_pool)
        .await
        .expect("apalis schema setup must succeed after node migrations");
    setup_jobs_schema(&jobs_pool)
        .await
        .expect("apalis schema setup must be idempotent");

    // Neither migrator poisons the other: the node's migrator
    // still validates cleanly after apalis has run.
    db.migrate()
        .await
        .expect("node migrations must still apply after apalis setup");

    // The two bookkeeping tables are separate.
    let apalis_versions: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM apalis_jobs._sqlx_migrations")
            .fetch_one(&jobs_pool)
            .await
            .expect("apalis bookkeeping rows");
    assert!(
        apalis_versions > 0,
        "apalis migrator must record its versions in apalis_jobs"
    );

    // Enqueue through the jobs pool: this exercises
    // apalis.push_job -> generate_ulid() resolution on a
    // jobs-pool session, the runtime path the search_path
    // design protects.
    enqueue_expire_stale_payments(&jobs_pool)
        .await
        .expect("enqueue through the jobs pool must succeed");
    let queued: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM apalis.jobs")
        .fetch_one(&jobs_pool)
        .await
        .expect("apalis jobs rows");
    assert!(queued >= 1, "enqueued expiry job must be in apalis.jobs");
}

#[tokio::test]
async fn execute_against_unreachable_db_errors_not_fake_success() {
    // Port 1 on loopback refuses connections: the handler path
    // must surface the database error, never report success.
    let db = NodeDb::connect_lazy("postgres://jobs:jobs@127.0.0.1:1/jobs_test").expect("lazy pool");
    let result = NodeJob::ExpireStalePayments.execute(&db).await;
    assert!(result.is_err(), "unreachable db must error, got {result:?}");
}
