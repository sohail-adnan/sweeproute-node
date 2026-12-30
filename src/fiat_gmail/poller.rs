//! The Gmail poller (feature `fiat-gmail`): a worker loop
//! in the node's established worker shape (db + secret
//! provider + shutdown watch), plus the per-connection poll
//! cycle the tests drive directly.
//!
//! One cycle, per connected connection:
//! 1. Resolve the access token from the secret provider;
//!    refresh it first when it is expired or unresolvable
//!    (rotated tokens go back through the secret provider;
//!    only references and fingerprints touch the database).
//! 2. Read the mailbox profile: its historyId is the poll
//!    watermark. Unchanged watermark, nothing to do.
//! 3. List message ids with a query built from the sender
//!    allowlist — the full mailbox is never listed, and mail
//!    from any other sender is never fetched.
//! 4. Fetch each message raw, judge it with the trust gate,
//!    extract the match fields of a verified alert, and
//!    record the judgement. The Gmail message id is unique
//!    per connection in the alerts table (a message id is
//!    only unique inside its own mailbox), so a re-polled
//!    message records nothing twice and one mailbox's ids
//!    never suppress another mailbox's alerts.
//! 5. Advance the watermark.
//!
//! A dead grant (refresh refused, or the API answers 401
//! after a refresh) marks the connection broken and stops
//! its polls; a transient failure records the error and the
//! next cycle retries. Mail content never leaves this
//! process: bodies are judged and extracted in memory and
//! dropped.

use std::sync::Arc;
use std::time::Duration;

use secrecy::{ExposeSecret, SecretString};
use time::OffsetDateTime;
use tokio::sync::watch;
use tracing::{info, warn};

use super::client::{GmailClient, MailAlertSource};
use super::extract::extract;
use super::oauth::GoogleOAuth;
use super::trust::{judge, parse_allowlist, AllowlistEntry, Verdict};
use super::{GmailAppConfig, GmailError};
use crate::db::{GmailConnectionRecord, NodeDb};
use crate::secrets::{SecretProvider, SecretRef};

/// What one poll cycle recorded for one connection.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct PollSummary {
    pub verified: usize,
    pub rejected: usize,
    pub already_recorded: usize,
}

/// Why a poll cycle stopped early. `broken` marks the
/// connection broken (dead grant); anything else is recorded
/// as a transient error and retried next cycle.
#[derive(Debug)]
struct PollFailure {
    message: String,
    broken: bool,
}

impl PollFailure {
    fn transient(message: String) -> Self {
        Self {
            message,
            broken: false,
        }
    }
    fn broken(message: String) -> Self {
        Self {
            message,
            broken: true,
        }
    }
}

fn api_failure(error: &GmailError) -> PollFailure {
    match error {
        GmailError::ApiStatus(401) => PollFailure::broken("gmail api answered 401".to_string()),
        other => PollFailure::transient(other.to_string()),
    }
}

/// The restricted list query for one connection: allowlisted
/// senders only, plus a lower time bound from the last poll
/// (with slack; the message-id unique constraint absorbs
/// the overlap). `None` when the allowlist is empty — there
/// is nothing this channel may look at.
#[must_use]
pub fn list_query(
    allowlist: &[AllowlistEntry],
    last_polled_at: Option<OffsetDateTime>,
) -> Option<String> {
    if allowlist.is_empty() {
        return None;
    }
    let senders = allowlist
        .iter()
        .map(|entry| format!("from:{}", entry.sender))
        .collect::<Vec<_>>()
        .join(" OR ");
    let mut query = format!("{{ {senders} }}");
    if let Some(polled_at) = last_polled_at {
        let epoch = polled_at.unix_timestamp().saturating_sub(600);
        if epoch > 0 {
            query.push_str(&format!(" after:{epoch}"));
        }
    }
    Some(query)
}

/// Resolve the app's client secret value for one grant call.
fn client_secret(
    secrets: &Arc<dyn SecretProvider>,
    app: &GmailAppConfig,
) -> Result<String, PollFailure> {
    let reference = SecretRef::parse(&app.client_secret_ref)
        .map_err(|_| PollFailure::broken("gmail client secret reference invalid".into()))?;
    secrets
        .get(&reference)
        .map(|value| value.expose_secret().to_string())
        .map_err(|_| PollFailure::broken("gmail client secret unavailable".into()))
}

/// The live access token for one connection, refreshing
/// first when the stored one is expired (or its reference no
/// longer resolves). A successful refresh rotates the stored
/// tokens through the secret provider.
async fn access_token(
    db: &NodeDb,
    secrets: &Arc<dyn SecretProvider>,
    app: &GmailAppConfig,
    connection: &GmailConnectionRecord,
) -> Result<String, PollFailure> {
    let expired = connection
        .token_expires_at
        .is_some_and(|at| at <= OffsetDateTime::now_utc() + time::Duration::seconds(60));
    if !expired {
        if let Some(reference_text) = &connection.access_token_ref {
            if let Ok(reference) = SecretRef::parse(reference_text) {
                if let Ok(value) = secrets.get(&reference) {
                    return Ok(value.expose_secret().to_string());
                }
            }
        }
    }
    let Some(refresh_text) = &connection.refresh_token_ref else {
        return Err(PollFailure::broken(
            "gmail refresh token missing".to_string(),
        ));
    };
    let refresh_reference = SecretRef::parse(refresh_text)
        .map_err(|_| PollFailure::broken("gmail refresh token reference invalid".into()))?;
    let refresh_value = secrets
        .get(&refresh_reference)
        .map_err(|_| PollFailure::broken("gmail refresh token unavailable".into()))?;
    let secret = client_secret(secrets, app)?;
    let oauth = GoogleOAuth::new(
        &app.client_id,
        &secret,
        &app.redirect_uri,
        app.token_base_url.as_deref(),
    )
    .map_err(|e| PollFailure::broken(e.to_string()))?;
    let grant = oauth
        .refresh(refresh_value.expose_secret())
        .await
        .map_err(|e| match e {
            GmailError::GrantRefused(_) => PollFailure::broken(e.to_string()),
            other => PollFailure::transient(other.to_string()),
        })?;
    let access_name = format!("gmail-{}-access-token", connection.id);
    let (new_access_ref, new_access_fingerprint) = secrets
        .put(
            &access_name,
            &SecretString::from(grant.access_token.clone()),
        )
        .map_err(|e| PollFailure::transient(e))?;
    let rotated_refresh = match &grant.refresh_token {
        Some(token) => {
            let refresh_name = format!("gmail-{}-refresh-token", connection.id);
            Some(
                secrets
                    .put(&refresh_name, &SecretString::from(token.clone()))
                    .map_err(|e| PollFailure::transient(e))?,
            )
        }
        None => None,
    };
    let refresh_parts = rotated_refresh
        .as_ref()
        .map(|(reference, fingerprint)| (reference.as_str(), fingerprint.as_str()));
    db.update_gmail_tokens(
        connection.id,
        new_access_ref.as_str(),
        &new_access_fingerprint,
        refresh_parts,
        grant.expires_in.map(|secs| secs as i64),
    )
    .await
    .map_err(|e| PollFailure::transient(e.to_string()))?;
    for old in [
        connection.access_token_ref.as_deref(),
        connection.refresh_token_ref.as_deref(),
    ]
    .into_iter()
    .flatten()
    {
        if old != new_access_ref.as_str()
            && refresh_parts.is_none_or(|(reference, _)| old != reference)
        {
            if let Ok(reference) = SecretRef::parse(old) {
                let _ = secrets.delete(&reference);
            }
        }
    }
    Ok(grant.access_token)
}

/// The fee gate a poll cycle applies before any
/// confirmation: `Ok` when the platform fee pull naming the
/// invoice is recorded, `Err` with the reason when it is
/// not. Production wiring (`poll_all`) injects the shared
/// registry gate (`crate::api::ensure_fee_pulled`); tests
/// inject stubs. The poller lives below the API layer, so
/// the gate arrives as a value, never as a state reference.
pub type FeeGate<'a> =
    dyn Fn(&crate::db::FiatInvoiceRecord) -> Result<(), String> + Send + Sync + 'a;

/// Poll one connection once: record new judgements, then
/// run the matcher over the connection's unmatched verified
/// alerts. A matched alert confirms its invoice only after
/// the fee gate passes (the hard fee rule); a failed gate
/// parks the invoice in `fee_owed` and leaves the alert
/// unmatched, so the next cycle retries on the poll
/// cadence. Returns the cycle summary and the invoices this
/// cycle confirmed.
/// Generic over the alert source so the same cycle runs
/// against the Gmail adapter in production and a stubbed
/// source in tests.
pub async fn poll_connection<S: MailAlertSource>(
    db: &NodeDb,
    secrets: &Arc<dyn SecretProvider>,
    app: &GmailAppConfig,
    source: &S,
    connection: &GmailConnectionRecord,
    fee_gate: &FeeGate<'_>,
) -> Result<(PollSummary, Vec<crate::db::FiatInvoiceRecord>), String> {
    match poll_cycle(db, secrets, app, source, connection, fee_gate).await {
        Ok(outcome) => Ok(outcome),
        Err(failure) => {
            let _ = db
                .set_gmail_poll_error(connection.id, &failure.message, failure.broken)
                .await;
            Err(failure.message)
        }
    }
}

/// Run the matcher over one connection's unmatched verified
/// alerts: for each match, run the fee gate first — the
/// hard fee rule (C39.E12 as extended 2026-12-30) binds this
/// path exactly as it binds the manual handlers. A passed
/// gate confirms through the existing fiat confirmation
/// path (method `bank_alert_email`, the design's evidence
/// label), closes any linked unified checkout, and records
/// the alert outcome. A failed gate parks the invoice in
/// `fee_owed` (the transition writes the audit row) and
/// leaves the alert unmatched: the payment stays visible,
/// and the next poll cycle re-attempts the pull and
/// confirms then — exactly one pull, exactly one
/// confirmation.
async fn match_connection_alerts(
    db: &NodeDb,
    connection: &GmailConnectionRecord,
    fee_gate: &FeeGate<'_>,
) -> Result<Vec<crate::db::FiatInvoiceRecord>, PollFailure> {
    let alerts = db
        .list_unmatched_gmail_alerts(connection.id)
        .await
        .map_err(|e| PollFailure::transient(e.to_string()))?;
    if alerts.is_empty() {
        return Ok(Vec::new());
    }
    let mut remaining = db
        .list_open_fiat_invoices(connection.tenant_id, connection.project_id)
        .await
        .map_err(|e| PollFailure::transient(e.to_string()))?;
    let mut confirmed = Vec::new();
    for alert in &alerts {
        match super::matcher::decide(alert, &remaining) {
            super::matcher::MatchDecision::Confirm(invoice_id) => {
                let candidate = remaining.iter().find(|invoice| invoice.id == invoice_id);
                let Some(candidate) = candidate else {
                    continue;
                };
                if let Err(reason) = fee_gate(candidate) {
                    db.mark_fiat_invoice_fee_owed(
                        connection.tenant_id,
                        connection.project_id,
                        invoice_id,
                        "gmail-poller",
                        &reason,
                    )
                    .await
                    .map_err(|e| PollFailure::transient(e.to_string()))?;
                    remaining.retain(|invoice| invoice.id != invoice_id);
                    continue;
                }
                let record = db
                    .confirm_fiat_invoice(
                        connection.tenant_id,
                        connection.project_id,
                        invoice_id,
                        "gmail-poller",
                        "bank_alert_email",
                        "fiat.invoice.bank_alert_confirmed",
                    )
                    .await
                    .map_err(|e| PollFailure::transient(e.to_string()))?;
                if let Some(record) = record {
                    db.close_unified_checkout_for_fiat_invoice(invoice_id, "gmail-poller")
                        .await
                        .map_err(|e| PollFailure::transient(e.to_string()))?;
                    db.set_gmail_alert_outcome(alert.id, "matched", Some(invoice_id))
                        .await
                        .map_err(|e| PollFailure::transient(e.to_string()))?;
                    remaining.retain(|invoice| invoice.id != invoice_id);
                    confirmed.push(record);
                }
            }
            super::matcher::MatchDecision::Review(candidate) => {
                db.set_gmail_alert_outcome(alert.id, "review", candidate)
                    .await
                    .map_err(|e| PollFailure::transient(e.to_string()))?;
            }
            super::matcher::MatchDecision::NoMatch => {}
        }
    }
    Ok(confirmed)
}

async fn poll_cycle<S: MailAlertSource>(
    db: &NodeDb,
    secrets: &Arc<dyn SecretProvider>,
    app: &GmailAppConfig,
    source: &S,
    connection: &GmailConnectionRecord,
    fee_gate: &FeeGate<'_>,
) -> Result<(PollSummary, Vec<crate::db::FiatInvoiceRecord>), PollFailure> {
    let token = access_token(db, secrets, app, connection).await?;
    let profile = source.profile(&token).await.map_err(|e| api_failure(&e))?;
    let mut summary = PollSummary::default();
    if connection.history_id.as_deref() != Some(profile.history_id.as_str()) {
        let allowlist = parse_allowlist(&connection.allowlist);
        if let Some(query) = list_query(&allowlist, connection.last_polled_at) {
            let mut page_token: Option<String> = None;
            for _page in 0..5 {
                let page = source
                    .list_message_ids(&token, &query, page_token.as_deref())
                    .await
                    .map_err(|e| api_failure(&e))?;
                for message_id in &page.message_ids {
                    let raw = source
                        .get_raw_message(&token, message_id)
                        .await
                        .map_err(|e| api_failure(&e))?;
                    let judged = judge(&raw, &allowlist);
                    let (amount_minor, currency, payer_name, payment_ref, outcome) =
                        match judged.verdict {
                            Verdict::Verified => {
                                let fields =
                                    judged.body_text.as_deref().map(extract).unwrap_or_default();
                                (
                                    fields.amount_minor,
                                    fields.currency,
                                    fields.payer_name,
                                    fields.payment_ref,
                                    "unmatched",
                                )
                            }
                            Verdict::Rejected => (None, None, None, None, "rejected"),
                        };
                    let inserted = db
                        .record_gmail_alert(
                            connection.id,
                            message_id,
                            &judged.sender,
                            judged.dkim_domain.as_deref(),
                            judged.spf_result.as_deref(),
                            judged.dkim_result.as_deref(),
                            judged.verdict.as_str(),
                            judged.reject_reason,
                            amount_minor,
                            currency.as_deref(),
                            payer_name.as_deref(),
                            payment_ref.as_deref(),
                            outcome,
                            None,
                        )
                        .await
                        .map_err(|e| PollFailure::transient(e.to_string()))?;
                    match (inserted, judged.verdict) {
                        (Some(_), Verdict::Verified) => summary.verified += 1,
                        (Some(_), Verdict::Rejected) => summary.rejected += 1,
                        (None, _) => summary.already_recorded += 1,
                    }
                }
                page_token = page.next_page_token;
                if page_token.is_none() {
                    break;
                }
            }
        }
    }
    let confirmed = match_connection_alerts(db, connection, fee_gate).await?;
    db.set_gmail_watermark(connection.id, &profile.history_id)
        .await
        .map_err(|e| PollFailure::transient(e.to_string()))?;
    Ok((summary, confirmed))
}

/// Poll every connected connection once. Each cycle applies
/// the shared fee gate before any confirmation it makes
/// (the same gate the HTTP confirmation handlers use, so a
/// bank-alert confirmation is fee-gated identically; a
/// failed gate parks the invoice in `fee_owed` and the next
/// cycle retries). Builds without the wallet registry have
/// no fee wallet at all, and their gate admits every match,
/// exactly as their handlers confirm without a pull.
pub async fn poll_all(state: &crate::api::NodeState, source: &GmailClient) {
    let Some(app) = state.gmail.clone() else {
        return;
    };
    let connections = match state.db.list_connected_gmail_connections().await {
        Ok(connections) => connections,
        Err(error) => {
            warn!(%error, "gmail poll: connection list failed");
            return;
        }
    };
    for connection in &connections {
        #[cfg(all(feature = "fiat", feature = "wallet-registry"))]
        let fee_gate: &FeeGate<'_> = &|invoice: &crate::db::FiatInvoiceRecord| {
            crate::api::ensure_fee_pulled(state, "gmail-poller", invoice).map(|_| ())
        };
        #[cfg(not(all(feature = "fiat", feature = "wallet-registry")))]
        let fee_gate: &FeeGate<'_> = &|_: &crate::db::FiatInvoiceRecord| Ok(());
        match poll_connection(
            &state.db,
            &state.secrets,
            &app,
            source,
            connection,
            fee_gate,
        )
        .await
        {
            Ok((summary, confirmed)) => {
                if summary.verified > 0 || summary.rejected > 0 || !confirmed.is_empty() {
                    info!(
                        connection = %connection.id,
                        verified = summary.verified,
                        rejected = summary.rejected,
                        confirmed = confirmed.len(),
                        "gmail poll cycle complete"
                    );
                }
            }
            Err(message) => {
                warn!(connection = %connection.id, error = %message, "gmail poll failed");
            }
        }
    }
}

/// The worker loop: poll on the central-config interval
/// until shutdown. Spawned only when the Gmail app is
/// configured; with the feature off, or unconfigured, no
/// worker exists (the design's feature-off rule).
pub async fn run_gmail_poll_loop(
    state: Arc<crate::api::NodeState>,
    mut shutdown: watch::Receiver<bool>,
) {
    let Some(app) = state.gmail.clone() else {
        return;
    };
    let poll_secs = crate::config::settings().gmail_poll_secs();
    info!(poll_secs, "gmail alert poll worker started");
    let source = match GmailClient::new(app.api_base()) {
        Ok(source) => source,
        Err(error) => {
            warn!(%error, "gmail poll worker could not build its client");
            return;
        }
    };
    let mut ticker = tokio::time::interval(Duration::from_secs(poll_secs));
    loop {
        tokio::select! {
            _ = ticker.tick() => {
                poll_all(&state, &source).await;
            }
            _ = shutdown.changed() => {
                if *shutdown.borrow() {
                    info!("gmail alert poll worker stopped");
                    break;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_query_restricts_to_allowlisted_senders() {
        let allowlist = vec![
            AllowlistEntry {
                sender: "alerts@hdfcbank.com".to_string(),
                dkim_domain: "hdfcbank.com".to_string(),
            },
            AllowlistEntry {
                sender: "alerts@icicibank.com".to_string(),
                dkim_domain: "icicibank.com".to_string(),
            },
        ];
        let query = list_query(&allowlist, None).expect("query");
        assert!(query.contains("from:alerts@hdfcbank.com"));
        assert!(query.contains("from:alerts@icicibank.com"));
        assert!(!query.contains("after:"));
        assert_eq!(list_query(&[], None), None);
    }
}
