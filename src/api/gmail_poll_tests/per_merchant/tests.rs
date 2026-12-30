//! Per-merchant Gmail poll tests (feature `fiat-gmail`,
//! clause C41): the tenant-isolation and per-connection
//! idempotency proofs for many mailboxes on one node. The
//! fixtures live in the parent module; this file holds the
//! two proofs that only exist once connections are
//! per merchant.

use super::*;

/// Create one merchant project in the fixture's tenant.
async fn seed_project(fx: &Fixture, name: &str, wallet: &str) -> Uuid {
    fx.db
        .create_project(
            fx.tenant_id,
            name,
            wallet,
            "merchant_absorbs",
            None,
            "secret://file/test-webhook-ref",
            "test-webhook-fingerprint",
            &crate::auth::sha256_hex(&format!("test-api-key-{name}-{}", fx.tenant_id)),
            0,
        )
        .await
        .expect("create project")
        .id
}

/// TENANT ISOLATION (clause C41.E2): an alert read from
/// merchant A's mailbox whose payment reference collides
/// with merchant B's open invoice must never confirm B's
/// invoice. The matcher pool for a connection is that
/// connection's own (tenant, project) scope only, so the
/// colliding reference finds no candidate in A's scope and
/// the alert lands in A's unmatched pile. The second stage
/// pins the same rule for the operator mailbox against a
/// merchant invoice: the operator scope is its own scope,
/// never a fallback pool over merchant invoices.
#[tokio::test]
async fn merchant_a_alert_with_reference_colliding_with_merchant_b_invoice_never_confirms_b() {
    let fx = fixture_with_messages(&[], 9001).await;
    let project_a = seed_project(
        &fx,
        "gmail-merchant-a",
        "0x100000000000000000000000000000000000000a",
    )
    .await;
    let project_b = seed_project(
        &fx,
        "gmail-merchant-b",
        "0x100000000000000000000000000000000000000b",
    )
    .await;
    // Merchant B's open invoice, its transaction reference
    // forced to the exact value merchant A's bank alert will
    // carry (references are derived from the invoice id in
    // production; the collision is staged directly, which is
    // the only way two scopes can ever share one reference).
    let invoice_b = seed_invoice(&fx, 100_000, Some(project_b)).await;
    sqlx::query("UPDATE fiat_invoices SET txn_ref = 'COLLIDE12345678' WHERE id = $1")
        .bind(invoice_b.id)
        .execute(fx.db.test_pool())
        .await
        .expect("force colliding reference");
    // Merchant A's own open invoice, for the operator stage.
    let invoice_a = seed_invoice(&fx, 100_000, Some(project_a)).await;

    // Stage 1: A's mailbox receives a verified alert quoting
    // B's reference and B's exact amount.
    let eml = eml_with_ref("COLLIDE12345678", "1,000.00", true);
    let fx = rebuild_with_messages(fx, &[("mA1", &eml)], 9002).await;
    let connection_a = seed_connection(&fx, false, Some(project_a)).await;
    let (summary, confirmed) = poll_connection(
        &fx.db,
        &fx.secrets,
        &fx.app,
        &fx.client,
        &connection_a,
        &allow_fee,
    )
    .await
    .expect("merchant A poll succeeds");
    assert_eq!(summary.verified, 1);
    assert!(
        confirmed.is_empty(),
        "a colliding reference in another merchant's scope confirms nothing"
    );
    let alerts_a = fx
        .db
        .list_gmail_alerts(connection_a.id, 10)
        .await
        .expect("list merchant A alerts");
    assert_eq!(alerts_a.len(), 1);
    assert_eq!(
        alerts_a[0].outcome, "unmatched",
        "the alert lands in merchant A's own unmatched pile"
    );
    assert_eq!(alerts_a[0].invoice_id, None);
    let open_b = fx
        .db
        .list_open_fiat_invoices(fx.tenant_id, Some(project_b))
        .await
        .expect("merchant B open invoices");
    assert_eq!(open_b.len(), 1, "merchant B's invoice is untouched");
    assert_eq!(open_b[0].id, invoice_b.id);
    assert_eq!(open_b[0].status, "awaiting_payment");

    // Stage 2: the operator's mailbox receives a verified
    // alert quoting merchant A's own reference and amount.
    // The operator connection matches operator-scope
    // invoices only, so A's invoice stays open and the
    // alert lands in the operator's unmatched pile.
    let eml_operator = eml_with_ref(&invoice_a.txn_ref, "1,000.00", true);
    let fx = rebuild_with_messages(fx, &[("mO1", &eml_operator)], 9003).await;
    let connection_operator = seed_connection(&fx, false, None).await;
    let (summary, confirmed) = poll_connection(
        &fx.db,
        &fx.secrets,
        &fx.app,
        &fx.client,
        &connection_operator,
        &allow_fee,
    )
    .await
    .expect("operator poll succeeds");
    assert_eq!(summary.verified, 1);
    assert!(
        confirmed.is_empty(),
        "the operator mailbox never confirms a merchant invoice"
    );
    let alerts_operator = fx
        .db
        .list_gmail_alerts(connection_operator.id, 10)
        .await
        .expect("list operator alerts");
    assert_eq!(alerts_operator.len(), 1);
    assert_eq!(alerts_operator[0].outcome, "unmatched");
    let open_a = fx
        .db
        .list_open_fiat_invoices(fx.tenant_id, Some(project_a))
        .await
        .expect("merchant A open invoices");
    assert_eq!(open_a.len(), 1, "merchant A's invoice is untouched");
    assert_eq!(open_a[0].id, invoice_a.id);
    fx.cleanup();
}

/// PER-CONNECTION IDEMPOTENCY (clause C41.E3, migration
/// 0029): a Gmail message id is unique only inside its own
/// mailbox. The same message id arriving in two different
/// connections' mailboxes records one alert row per
/// connection; before 0029 the second mailbox's copy was
/// silently dropped as already recorded.
#[tokio::test]
async fn same_message_id_in_two_mailboxes_records_one_alert_per_connection() {
    let fx = fixture(9001).await;
    let project = seed_project(
        &fx,
        "gmail-merchant-idem",
        "0x100000000000000000000000000000000000000c",
    )
    .await;
    let operator = seed_connection(&fx, false, None).await;
    let merchant = seed_connection(&fx, false, Some(project)).await;

    // The default fixture's mailbox holds m1 (verified) and
    // m2 (forged). Both connections poll the same stubbed
    // Google, so both mailboxes "contain" the same ids.
    let (operator_summary, _) = poll_connection(
        &fx.db,
        &fx.secrets,
        &fx.app,
        &fx.client,
        &operator,
        &allow_fee,
    )
    .await
    .expect("operator poll succeeds");
    assert_eq!(operator_summary.verified, 1);
    assert_eq!(operator_summary.rejected, 1);

    let (merchant_summary, _) = poll_connection(
        &fx.db,
        &fx.secrets,
        &fx.app,
        &fx.client,
        &merchant,
        &allow_fee,
    )
    .await
    .expect("merchant poll succeeds");
    assert_eq!(
        merchant_summary.verified, 1,
        "the merchant mailbox's own copy of m1 is judged, not suppressed"
    );
    assert_eq!(merchant_summary.rejected, 1);
    assert_eq!(merchant_summary.already_recorded, 0);

    let operator_alerts = fx
        .db
        .list_gmail_alerts(operator.id, 10)
        .await
        .expect("operator alerts");
    let merchant_alerts = fx
        .db
        .list_gmail_alerts(merchant.id, 10)
        .await
        .expect("merchant alerts");
    assert_eq!(operator_alerts.len(), 2);
    assert_eq!(merchant_alerts.len(), 2);
    assert!(
        merchant_alerts
            .iter()
            .all(|alert| alert.connection_id == merchant.id),
        "each alert row belongs to its own connection"
    );
    fx.cleanup();
}
