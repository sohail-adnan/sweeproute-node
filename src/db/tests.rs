use super::*;

#[test]
fn test_webhook_lease_sql_guards_stale_worker() {
    assert!(CLAIM_DUE_WEBHOOKS_SQL.contains("lease_expires_at"));
    assert!(CLAIM_DUE_WEBHOOKS_SQL.contains("lease_token = gen_random_uuid()"));
    assert!(CLAIM_DUE_WEBHOOKS_SQL.contains("SKIP LOCKED"));
    assert!(MARK_WEBHOOK_RESULT_SQL.contains("lease_token = $2"));
    assert!(MARK_WEBHOOK_RESULT_SQL.contains("attempts = attempts + 1"));
    assert!(MARK_WEBHOOK_RESULT_SQL.contains("status = 'pending'"));
    assert!(RETRY_WEBHOOK_SQL.contains("w.status = 'failed'"));
    assert!(RETRY_WEBHOOK_SQL.contains("attempts = 0"));
    // Pending TOTP promotion: bound ref, unexpired, atomic step claim,
    // and no secret-value column is ever written.
    assert!(PROMOTE_TOTP_PENDING_SQL.contains("totp_pending_secret_ref = $2"));
    assert!(PROMOTE_TOTP_PENDING_SQL.contains("totp_pending_expires_at > now()"));
    assert!(PROMOTE_TOTP_PENDING_SQL.contains("last_totp_step < $3"));
    assert!(!PROMOTE_TOTP_PENDING_SQL.contains("secret_hex"));
    assert!(RETRY_WEBHOOK_SQL.contains("lease_token = NULL"));
    assert!(CLAIM_DUE_WEBHOOKS_SQL.contains("p.webhook_secret_fingerprint"));
}

#[test]
fn webhook_secret_rotation_is_tenant_scoped_and_returns_old_reference() {
    assert!(UPDATE_PROJECT_WEBHOOK_SQL.contains("WHERE id = $1 AND tenant_id = $2"));
    assert!(UPDATE_PROJECT_WEBHOOK_SQL.contains("FOR UPDATE"));
    assert!(UPDATE_PROJECT_WEBHOOK_SQL.contains("previous_webhook_secret_ref"));
    assert!(UPDATE_PROJECT_WEBHOOK_SQL.contains("webhook_secret_ref = COALESCE($5"));
    assert!(UPDATE_PROJECT_WEBHOOK_SQL.contains("webhook_secret_fingerprint = COALESCE($6"));
    assert!(!UPDATE_PROJECT_WEBHOOK_SQL.contains(concat!("webhook_secret", " =")));
    assert!(
        UPDATE_PROJECT_WEBHOOK_SQL.contains("webhook_secret_ref AS previous_webhook_secret_ref")
    );
    assert!(UPDATE_PROJECT_WEBHOOK_SQL.contains("FOR UPDATE"));
    assert!(UPDATE_PROJECT_WEBHOOK_SQL.contains("replaced_webhook_secret_ref"));
    assert!(CLAIM_DUE_WEBHOOKS_SQL.contains("FOR UPDATE OF w SKIP LOCKED"));
}

#[test]
fn deposit_event_replays_are_canonical_and_identity_preserving() {
    assert_eq!(canonical_tx_hash("  0xAbCdEF  "), "0xabcdef".to_string());
    assert!(RECORD_DEPOSIT_EVENT_SQL.contains("ON CONFLICT (chain_id, tx_hash, log_index)"));
    assert!(RECORD_DEPOSIT_EVENT_SQL.contains("deposit_events.payment_id = EXCLUDED.payment_id"));
    assert!(RECORD_DEPOSIT_EVENT_SQL.contains("deposit_events.amount = EXCLUDED.amount"));
    assert!(RECORD_DEPOSIT_EVENT_SQL.contains("removed = EXCLUDED.removed"));
}

#[test]
fn confirmation_reconciliation_locks_rows_before_transitioning() {
    assert!(RECONCILE_CONFIRMATIONS_SQL.contains("p.status = 'confirming'"));
    assert!(RECONCILE_CONFIRMATIONS_SQL.contains("NOT e.removed"));
    assert!(RECONCILE_CONFIRMATIONS_SQL.contains("FOR UPDATE OF p"));
    assert!(!RECONCILE_CONFIRMATIONS_SQL.contains("GROUP BY"));
}

#[test]
fn complete_payment_reorg_is_recorded_as_a_downgrade() {
    assert!(is_reorg_downgrade("complete", "pending"));
    assert!(is_reorg_downgrade("complete", "scanning"));
    assert!(!is_reorg_downgrade("complete", "complete"));
    assert!(!is_reorg_downgrade("confirming", "scanning"));
}

#[test]
fn sweep_claim_and_audit_are_transaction_safe() {
    assert!(CLAIM_DUE_SWEEP_PAYMENTS_SQL.contains("p.status = 'complete'"));
    assert!(CLAIM_DUE_SWEEP_PAYMENTS_SQL.contains("p.sweep_batch_id IS NULL"));
    assert!(CLAIM_DUE_SWEEP_PAYMENTS_SQL.contains("FOR UPDATE OF p SKIP LOCKED"));
    assert!(WRITE_AUDIT_TX_SQL.contains("tenant_id, action, details"));
    // OWASP LOW-7: a failed login with no known tenant still
    // writes an audit row, with tenant NULL and the user id
    // (when known) bound as $1.
    assert!(WRITE_AUDIT_DETACHED_SQL.contains("VALUES (NULL,$1,$2,$3)"));
    // C11.E2: due-ness is decided in SQL before LIMIT 50, so not-due
    // payments can never fill the window and starve a due payment behind
    // them; $3 is the manual-trigger bypass, mirroring should_trigger_sweep.
    let due_at = CLAIM_DUE_SWEEP_PAYMENTS_SQL
        .find("s.last_swept_at IS NULL")
        .expect("claim SQL must filter due payments in SQL");
    let limit_at = CLAIM_DUE_SWEEP_PAYMENTS_SQL
        .find("LIMIT 50")
        .expect("claim SQL must keep the batch cap");
    assert!(due_at < limit_at, "due filter must precede LIMIT 50");
    assert!(CLAIM_DUE_SWEEP_PAYMENTS_SQL.contains("AND ($3"));
    assert!(CLAIM_DUE_SWEEP_PAYMENTS_SQL.contains("min_sweep_amount"));
    assert!(CLAIM_DUE_SWEEP_PAYMENTS_SQL.contains("max_sweep_wait_secs"));
}

#[test]
fn sr_pay_05_payment_webhook_payload_carries_coin_and_network() {
    // SR-PAY-05: merchant plugin must be able to check exact amount,
    // coin and network, so the signed payload carries token fields.
    let pid = uuid::Uuid::new_v4();
    let payload = payment_webhook_payload(
        "payment.complete",
        pid,
        "test2-order-3326",
        84532,
        "0x036CbD53842c5426634e7929541eC2318f3dCF7e",
        6,
        "10000000",
        3,
    );
    assert_eq!(payload["event"], "payment.complete");
    assert_eq!(payload["paymentId"], pid.to_string());
    assert_eq!(payload["orderId"], "test2-order-3326");
    assert_eq!(payload["chainId"], 84532);
    assert_eq!(
        payload["tokenAddress"],
        "0x036CbD53842c5426634e7929541eC2318f3dCF7e"
    );
    assert_eq!(payload["tokenDecimals"], 6);
    assert_eq!(payload["receivedAmount"], "10000000");
    assert_eq!(payload["confirmations"], 3);
    assert!(RECONCILE_CONFIRMATIONS_SQL.contains("p.token_address"));
    assert!(RECONCILE_CONFIRMATIONS_SQL.contains("p.token_decimals"));
    assert!(RECONCILE_CONFIRMATIONS_SQL.contains("d.order_id"));
}
