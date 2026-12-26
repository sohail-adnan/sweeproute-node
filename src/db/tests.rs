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
    assert!(PROMOTE_TOTP_PENDING_SQL.contains("totp_secret_hex = NULL"));
    assert!(RETRY_WEBHOOK_SQL.contains("lease_token = NULL"));
    assert!(
        UPDATE_PROJECT_WEBHOOK_SQL.contains("webhook_secret_ref AS previous_webhook_secret_ref")
    );
    assert!(UPDATE_PROJECT_WEBHOOK_SQL.contains("FOR UPDATE"));
    assert!(UPDATE_PROJECT_WEBHOOK_SQL.contains("replaced_webhook_secret_ref"));
}
