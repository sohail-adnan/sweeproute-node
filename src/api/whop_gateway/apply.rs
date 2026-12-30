//! Webhook event application for the Whop adapter (feature
//! `fiat-whop`, CONTRACTS C39): the claim, the belonging
//! checks' second half, and the per-kind apply steps the
//! webhook route in the parent module calls after a delivery
//! has been verified. Split from `whop_gateway.rs` for the
//! file-size gate; the security order (verify, claim, belong,
//! apply) is owned by the parent, the state effects live here.

use axum::{http::StatusCode, Json};
use serde_json::{json, Value};
use uuid::Uuid;

use crate::api::session::err;
use crate::api::NodeState;
use crate::db::{FiatInvoiceRecord, WhopLedgerInsert, WhopSessionRecord};
use crate::whop_gateway::{apply_payment_event, SessionStatus, WhopEventKind};

use super::db_error;

/// Read a minor-unit integer out of a payload field, tolerating
/// a bare number or an `{amount}` object. Anything else is
/// absent, never guessed (the whop_api rule, applied to
/// webhook payloads too).
fn payload_minor(value: Option<&Value>) -> Option<i64> {
    match value {
        Some(Value::Number(number)) => number.as_i64(),
        Some(Value::Object(map)) => payload_minor(map.get("amount")),
        _ => None,
    }
}

/// Record one verified delivery under an outcome. `false`
/// means this (connection, webhook-id) was already recorded —
/// a redelivery.
pub(super) async fn claim_event(
    state: &NodeState,
    connection_id: Uuid,
    webhook_id: &str,
    event_type: &str,
    body_sha256: &str,
    outcome: &'static str,
) -> Result<bool, (StatusCode, Json<Value>)> {
    state
        .db
        .record_whop_webhook_event(connection_id, webhook_id, event_type, body_sha256, outcome)
        .await
        .map_err(|_| db_error())
}

/// Apply one verified, claimed, belonging event. Errors are
/// returned so the webhook handler can release the claim and
/// let Whop retry; every step is conditional or idempotent.
pub(super) async fn apply_event(
    state: &NodeState,
    session: &WhopSessionRecord,
    event_type: &str,
    data: &Value,
) -> Result<(), (StatusCode, Json<Value>)> {
    let kind = WhopEventKind::from_event_type(event_type);
    let db = &state.db;
    // Name the payment on the session the first time any event
    // carries it (payment events carry the payment object
    // itself; refund/dispute objects name it in payment_id).
    let payment_id = if kind.is_payment_event() {
        data.get("id").and_then(Value::as_str)
    } else {
        data.get("payment_id").and_then(Value::as_str)
    };
    if let Some(payment_id) = payment_id.filter(|id| id.starts_with("pay_")) {
        db.set_whop_session_payment_id(session.id, payment_id)
            .await
            .map_err(|_| db_error())?;
    }
    match kind {
        WhopEventKind::PaymentSucceeded => apply_payment_succeeded(state, session, data).await,
        WhopEventKind::PaymentPending
        | WhopEventKind::PaymentAuthorized
        | WhopEventKind::PaymentRequiresAction => {
            // In-flight signals move only sessions that are
            // still in flight — never a disputed, paid or
            // finished one.
            let current = SessionStatus::parse(&session.status).ok_or_else(db_error)?;
            if matches!(current, SessionStatus::Created | SessionStatus::Pending)
                && let Ok(next) = apply_payment_event(current, kind)
            {
                db.update_whop_session_status(session.id, &[current.as_str()], next.as_str())
                    .await
                    .map_err(|_| db_error())?;
            }
            Ok(())
        }
        WhopEventKind::PaymentFailed | WhopEventKind::PaymentCanceled => {
            db.update_whop_session_status(session.id, &["created", "pending"], "failed")
                .await
                .map_err(|_| db_error())?;
            Ok(())
        }
        WhopEventKind::RefundCreated | WhopEventKind::RefundUpdated => {
            apply_refund_event(state, session, data).await
        }
        WhopEventKind::DisputeCreated => {
            insert_dispute_ledger(state, session, data, "dispute_opened").await?;
            db.update_whop_session_status(session.id, &["paid"], "disputed")
                .await
                .map_err(|_| db_error())?;
            Ok(())
        }
        WhopEventKind::DisputeUpdated => apply_dispute_update(state, session, data).await,
        WhopEventKind::DisputeAlert => {
            insert_dispute_ledger(state, session, data, "dispute_alert").await
        }
        WhopEventKind::Unknown => Ok(()),
    }
}

/// Whether a fee pull naming this invoice already sits in
/// the wallet registry's ledger — the retry dedupe for the
/// fee gate below: a pull is recorded at most once per
/// invoice, however often a delivery is re-applied.
fn fee_pull_recorded(state: &NodeState, invoice_id: Uuid) -> bool {
    let Ok(guard) = state.wallet_registry.lock() else {
        return false;
    };
    guard
        .fee_pulls()
        .iter()
        .any(|pull| pull.invoice_id.as_deref() == Some(invoice_id.to_string().as_str()))
}

/// The fee gate (C39.E12, Sohail's standing rule 2026-12-30):
/// the platform fee — USD 1.00 + 1% of the invoice amount,
/// locked at invoice creation — must be pulled from the fee
/// wallet BEFORE the invoice may confirm, on this gateway
/// exactly as on every other. A pull that cannot be recorded
/// (no funded operator main wallet, allowance exhausted,
/// registry unavailable) parks the session in `fee_owed` with
/// the reason written to the audit log and fails the
/// delivery, so the webhook claim is released and Whop's
/// retry re-attempts the pull once the wallet is funded;
/// the invoice is never confirmed first and explained later.
/// The pull is attempted against the unconfirmed invoice
/// record (the shared helper reads only invoice fields);
/// the Whop path deliberately calls it before confirming,
/// where the older rails call it after — the gate is the
/// difference, and it is this adapter's rule to enforce.
async fn ensure_fee_pulled(
    state: &NodeState,
    session: &WhopSessionRecord,
    invoice: &FiatInvoiceRecord,
) -> Result<(), (StatusCode, Json<Value>)> {
    if fee_pull_recorded(state, invoice.id) {
        return Ok(());
    }
    let outcome = crate::api::record_fee_pull_on_confirm(state, "whop-webhook", invoice);
    if outcome.get("recorded").and_then(Value::as_bool) == Some(true) {
        return Ok(());
    }
    let reason = outcome
        .get("error")
        .and_then(Value::as_str)
        .unwrap_or("fee pull could not be recorded")
        .to_string();
    let db = &state.db;
    db.update_whop_session_status(session.id, &["created", "pending", "fee_owed"], "fee_owed")
        .await
        .map_err(|_| db_error())?;
    db.write_audit(
        session.tenant_id,
        None,
        "whop.fee_pull_failed",
        json!({
            "sessionId": session.id,
            "invoiceId": invoice.id,
            "reason": reason,
        }),
    )
    .await
    .map_err(|_| db_error())?;
    Err(err(
        StatusCode::SERVICE_UNAVAILABLE,
        format!("platform fee could not be collected: {reason}"),
    ))
}

/// The one confirming event. A verified success whose payload
/// carries a readable amount that differs from the invoice
/// snapshot goes to review instead of confirming — a human
/// resolves it; nothing is auto-confirmed on a mismatch.
/// Otherwise the fee gate runs first (C39.E12): the invoice
/// confirms only once the platform fee pull is recorded.
async fn apply_payment_succeeded(
    state: &NodeState,
    session: &WhopSessionRecord,
    data: &Value,
) -> Result<(), (StatusCode, Json<Value>)> {
    let db = &state.db;
    let reported = payload_minor(data.get("total")).or_else(|| payload_minor(data.get("amount")));
    if let Some(reported) = reported
        && reported != session.amount_minor
    {
        db.update_whop_session_status(
            session.id,
            &["created", "pending", "paid", "fee_owed"],
            "needs_review",
        )
        .await
        .map_err(|_| db_error())?;
        db.write_audit(
            session.tenant_id,
            None,
            "whop.amount_mismatch",
            json!({
                "sessionId": session.id,
                "expectedMinor": session.amount_minor,
                "reportedMinor": reported,
            }),
        )
        .await
        .map_err(|_| db_error())?;
        return Ok(());
    }
    match session.status.as_str() {
        "created" | "pending" | "fee_owed" => {
            let invoice = db
                .get_fiat_invoice_scoped(
                    session.tenant_id,
                    Some(session.project_id),
                    session.fiat_invoice_id,
                )
                .await
                .map_err(|_| db_error())?
                .ok_or_else(db_error)?;
            ensure_fee_pulled(state, session, &invoice).await?;
            // Confirm through the shared path. The update is
            // conditional: `None` means another path confirmed
            // the invoice first — the close below records the
            // outcome either way, and every step here is safe
            // to re-apply on a redelivery.
            db.confirm_fiat_invoice(
                session.tenant_id,
                Some(session.project_id),
                session.fiat_invoice_id,
                "whop-webhook",
                "whop",
                "fiat.invoice.whop_confirmed",
            )
            .await
            .map_err(|_| db_error())?;
            db.close_unified_checkout(session.unified_checkout_id, "whop", "whop-webhook")
                .await
                .map_err(|_| db_error())?;
            db.update_whop_session_status(session.id, &["created", "pending", "fee_owed"], "paid")
                .await
                .map_err(|_| db_error())?;
            Ok(())
        }
        // A success arriving after a recorded failure is a
        // money surprise: review, never a silent confirm.
        "failed" => {
            db.update_whop_session_status(session.id, &["failed"], "needs_review")
                .await
                .map_err(|_| db_error())?;
            Ok(())
        }
        _ => Ok(()),
    }
}

/// A provider refund report: a ledger row with Whop's amount,
/// then the session's refunded state from the ledger sum.
/// Partial refunds leave the session `paid` with the rows as
/// the record; the invoice's confirmation is never rewritten.
async fn apply_refund_event(
    state: &NodeState,
    session: &WhopSessionRecord,
    data: &Value,
) -> Result<(), (StatusCode, Json<Value>)> {
    let db = &state.db;
    let amount = payload_minor(data.get("amount"));
    db.insert_whop_ledger_event(&WhopLedgerInsert {
        tenant_id: session.tenant_id,
        project_id: session.project_id,
        session_id: Some(session.id),
        kind: "refund",
        provider_object_id: data
            .get("id")
            .and_then(Value::as_str)
            .map(str::to_string)
            .or_else(|| session.whop_payment_id.clone()),
        amount_minor: amount,
        currency: Some(session.currency.clone()),
        dispute_status: None,
        origin: "provider",
        idempotency_key: None,
        detail: Some("refund reported by Whop".to_string()),
    })
    .await
    .map_err(|_| db_error())?;
    if amount.is_some() {
        let total = db
            .sum_whop_refunds_minor(session.id)
            .await
            .map_err(|_| db_error())?;
        if total >= session.amount_minor && session.status == "paid" {
            db.update_whop_session_status(session.id, &["paid"], "refunded")
                .await
                .map_err(|_| db_error())?;
        }
    }
    Ok(())
}

async fn insert_dispute_ledger(
    state: &NodeState,
    session: &WhopSessionRecord,
    data: &Value,
    kind: &'static str,
) -> Result<(), (StatusCode, Json<Value>)> {
    state
        .db
        .insert_whop_ledger_event(&WhopLedgerInsert {
            tenant_id: session.tenant_id,
            project_id: session.project_id,
            session_id: Some(session.id),
            kind,
            provider_object_id: data
                .get("id")
                .and_then(Value::as_str)
                .map(str::to_string)
                .or_else(|| session.whop_payment_id.clone()),
            amount_minor: payload_minor(data.get("amount")),
            currency: Some(session.currency.clone()),
            dispute_status: data
                .get("status")
                .and_then(Value::as_str)
                .map(str::to_string),
            origin: "provider",
            idempotency_key: None,
            detail: Some("dispute event reported by Whop".to_string()),
        })
        .await
        .map_err(|_| db_error())?;
    Ok(())
}

/// A dispute update: the outcome is read defensively from the
/// payload's status text. A won/lost reading moves the
/// session and lands as its own ledger kind; anything else is
/// recorded as an update and the session stays `disputed`. A
/// lost dispute is final money truth — no refund record will
/// ever exist for it at Whop.
async fn apply_dispute_update(
    state: &NodeState,
    session: &WhopSessionRecord,
    data: &Value,
) -> Result<(), (StatusCode, Json<Value>)> {
    let status_text = data
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_lowercase();
    let (kind, target) = if status_text.contains("won") {
        ("dispute_won", Some("dispute_won"))
    } else if status_text.contains("lost") {
        ("dispute_lost", Some("dispute_lost"))
    } else {
        ("dispute_updated", None)
    };
    insert_dispute_ledger(state, session, data, kind).await?;
    if let Some(target) = target {
        state
            .db
            .update_whop_session_status(session.id, &["disputed"], target)
            .await
            .map_err(|_| db_error())?;
    }
    Ok(())
}
