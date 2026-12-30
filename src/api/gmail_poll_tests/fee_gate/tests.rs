//! Fee-gate Gmail poll tests (feature `fiat-gmail`,
//! clause C45): the bank-alert path under the hard fee
//! rule. The fixtures live in the parent module.

use super::*;

/// Count the `fiat.fee_pull_failed` audit rows in the
/// fixture's database (the fee-owed parking audit).
async fn fee_owed_audit_count(db: &NodeDb) -> i64 {
    sqlx::query_scalar("SELECT COUNT(*) FROM audit_logs WHERE action = 'fiat.fee_pull_failed'")
        .fetch_one(db.test_pool())
        .await
        .expect("count fee-owed audit rows")
}

#[tokio::test]
async fn c45_gmail_alert_parks_fee_owed_then_confirms_when_gate_opens() {
    // The hard fee rule on the bank-alert path (C39.E12 as
    // extended 2026-12-30): a verified alert whose match
    // cannot record its fee pull must NOT confirm its
    // invoice. The gate is injected here as a refusing stub,
    // the way the registry gate refuses while the fee wallet
    // cannot pay; production wiring injects the real gate.
    let fx = fixture_with_messages(&[], 9001).await;
    let invoice = seed_invoice(&fx, 100_000, None).await;
    let eml = eml_with_ref(&invoice.txn_ref, "1,000.00", true);
    let fx = rebuild_with_messages(fx, &[("m1", &eml)], 9002).await;
    let connection = seed_connection(&fx, false, None).await;
    let refuse_fee = |_invoice: &crate::db::FiatInvoiceRecord| -> Result<(), String> {
        Err("no operator main wallet registered".to_string())
    };

    let (summary, confirmed) = poll_connection(
        &fx.db,
        &fx.secrets,
        &fx.app,
        &fx.client,
        &connection,
        &refuse_fee,
    )
    .await
    .expect("poll succeeds");
    assert_eq!(summary.verified, 1);
    assert!(confirmed.is_empty(), "a failed fee gate confirms nothing");

    // The invoice is parked in `fee_owed`: still in the open
    // pool (visible, not lost, not confirmed), the alert
    // stays unmatched for the retry, and the parking wrote
    // exactly one audit row.
    let open = fx
        .db
        .list_open_fiat_invoices(fx.tenant_id, None)
        .await
        .expect("list open invoices");
    assert_eq!(open.len(), 1);
    assert_eq!(open[0].id, invoice.id);
    assert_eq!(open[0].status, "fee_owed");
    let alerts = fx
        .db
        .list_gmail_alerts(connection.id, 10)
        .await
        .expect("list alerts");
    assert_eq!(alerts.len(), 1);
    assert_eq!(alerts[0].outcome, "unmatched");
    assert_eq!(fee_owed_audit_count(&fx.db).await, 1);

    // A later cycle with the gate still closed re-attempts
    // the pull on the poll cadence and fails again: still
    // parked, still unmatched, and no second audit row —
    // only the transition into `fee_owed` audits.
    let after = fx
        .db
        .get_gmail_connection(fx.tenant_id, None)
        .await
        .expect("read connection")
        .expect("connection row");
    let (_summary, confirmed) = poll_connection(
        &fx.db,
        &fx.secrets,
        &fx.app,
        &fx.client,
        &after,
        &refuse_fee,
    )
    .await
    .expect("second poll succeeds");
    assert!(
        confirmed.is_empty(),
        "the retry confirms nothing while the gate is closed"
    );
    assert_eq!(fee_owed_audit_count(&fx.db).await, 1);

    // The gate opens (the fee wallet is funded): the next
    // cycle confirms the parked invoice from `fee_owed`,
    // with the bank-alert evidence, and matches the alert.
    let (_summary, confirmed) =
        poll_connection(&fx.db, &fx.secrets, &fx.app, &fx.client, &after, &allow_fee)
            .await
            .expect("third poll succeeds");
    assert_eq!(confirmed.len(), 1);
    assert_eq!(confirmed[0].id, invoice.id);
    assert_eq!(confirmed[0].status, "operator_confirmed");
    assert_eq!(
        confirmed[0].confirmation_method.as_deref(),
        Some("bank_alert_email")
    );
    let alerts = fx
        .db
        .list_gmail_alerts(connection.id, 10)
        .await
        .expect("list alerts after retry");
    assert_eq!(alerts[0].outcome, "matched");
    assert_eq!(alerts[0].invoice_id, Some(invoice.id));
    fx.cleanup();
}
