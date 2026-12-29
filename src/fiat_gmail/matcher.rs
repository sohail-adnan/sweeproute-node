//! Alert-to-invoice matching (pure): the design's fixed
//! matching order over one connection's open invoices.
//!
//! 1. **Reference first.** The alert's payment reference is
//!    compared with each open invoice's transaction
//!    reference and with any payer-reported UTR on it. One
//!    candidate whose amount and currency also agree (when
//!    the alert carries them) confirms. A reference match
//!    with a disagreeing amount is partial evidence: review,
//!    never confirm. More than one candidate: review.
//! 2. **Amount + payer name second, only when the alert
//!    carries no reference.** Invoices in this system carry
//!    no expected payer name, so this leg can never prove a
//!    match on its own: an exact amount-and-currency hit is
//!    the design's "amount alone" partial case and goes to
//!    the review queue. Nothing here invents a name source
//!    to make the leg confirm.
//! 3. No candidate at all: the alert stays unmatched; a
//!    later poll retries it (an invoice created after the
//!    alert can still match it).
//!
//! The decision is pure; the poller performs the effects
//! (confirmation through the existing fiat confirmation
//! path, outcome writes) for the returned decision.

use uuid::Uuid;

use crate::db::{FiatInvoiceRecord, GmailAlertRecord};

/// What the poller should do with one verified alert.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MatchDecision {
    /// Confirm this invoice through the fiat confirmation
    /// path with the `bank alert match` evidence.
    Confirm(Uuid),
    /// Partial or ambiguous evidence: send the alert to the
    /// review queue, naming the candidate when there is one.
    Review(Option<Uuid>),
    /// No candidate: leave the alert unmatched.
    NoMatch,
}

/// Decide one verified alert against the scope's open
/// invoices (statuses `awaiting_payment` and `utr_reported`).
#[must_use]
pub fn decide(alert: &GmailAlertRecord, open: &[FiatInvoiceRecord]) -> MatchDecision {
    if let Some(reference) = alert.payment_ref.as_deref() {
        let by_reference: Vec<&FiatInvoiceRecord> = open
            .iter()
            .filter(|invoice| {
                invoice.txn_ref == reference || invoice.payer_utr.as_deref() == Some(reference)
            })
            .collect();
        return match by_reference.as_slice() {
            [invoice] => {
                let amount_agrees = alert
                    .amount_minor
                    .is_none_or(|amount| amount == invoice.amount_fiat_minor);
                let currency_agrees = alert
                    .currency
                    .as_deref()
                    .is_none_or(|currency| currency == invoice.currency);
                if amount_agrees && currency_agrees {
                    MatchDecision::Confirm(invoice.id)
                } else {
                    MatchDecision::Review(Some(invoice.id))
                }
            }
            [] => MatchDecision::NoMatch,
            _ => MatchDecision::Review(None),
        };
    }
    if let (Some(amount), Some(currency)) = (alert.amount_minor, alert.currency.as_deref()) {
        let by_amount: Vec<&FiatInvoiceRecord> = open
            .iter()
            .filter(|invoice| invoice.amount_fiat_minor == amount && invoice.currency == currency)
            .collect();
        return match by_amount.as_slice() {
            [invoice] => MatchDecision::Review(Some(invoice.id)),
            [] => MatchDecision::NoMatch,
            _ => MatchDecision::Review(None),
        };
    }
    MatchDecision::NoMatch
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::OffsetDateTime;

    fn invoice(id: Uuid, txn_ref: &str, amount: i64) -> FiatInvoiceRecord {
        FiatInvoiceRecord {
            id,
            tenant_id: Uuid::new_v4(),
            project_id: None,
            rail_account_id: Uuid::new_v4(),
            external_ref: "order-1".to_string(),
            amount_fiat_minor: amount,
            currency: "INR".to_string(),
            amount_usd_micros: 1_200_000,
            txn_ref: txn_ref.to_string(),
            status: "awaiting_payment".to_string(),
            payer_utr: None,
            utr_reported_at: None,
            confirmation_method: None,
            confirmed_by: None,
            confirmed_at: None,
            created_at: OffsetDateTime::from_unix_timestamp(1_700_000_000)
                .expect("fixed test timestamp"),
        }
    }

    fn alert(reference: Option<&str>, amount: Option<i64>) -> GmailAlertRecord {
        GmailAlertRecord {
            id: Uuid::new_v4(),
            connection_id: Uuid::new_v4(),
            gmail_message_id: "m1".to_string(),
            sender: "alerts@hdfcbank.com".to_string(),
            dkim_domain: Some("hdfcbank.com".to_string()),
            spf_result: Some("pass".to_string()),
            dkim_result: Some("pass".to_string()),
            verdict: "verified".to_string(),
            reject_reason: None,
            amount_minor: amount,
            currency: Some("INR".to_string()),
            payer_name: Some("TEST PAYER".to_string()),
            payment_ref: reference.map(str::to_string),
            outcome: "unmatched".to_string(),
            invoice_id: None,
            received_at: None,
        }
    }

    #[test]
    fn reference_match_with_agreeing_amount_confirms() {
        let id = Uuid::new_v4();
        let open = vec![invoice(id, "REF123", 100_000)];
        assert_eq!(
            decide(&alert(Some("REF123"), Some(100_000)), &open),
            MatchDecision::Confirm(id)
        );
    }

    #[test]
    fn reference_match_via_reported_utr_confirms() {
        let id = Uuid::new_v4();
        let mut inv = invoice(id, "TXNREF", 100_000);
        inv.payer_utr = Some("UTR999".to_string());
        inv.status = "utr_reported".to_string();
        assert_eq!(
            decide(&alert(Some("UTR999"), Some(100_000)), &[inv]),
            MatchDecision::Confirm(id)
        );
    }

    #[test]
    fn reference_match_with_wrong_amount_goes_to_review() {
        let id = Uuid::new_v4();
        let open = vec![invoice(id, "REF123", 90_000)];
        assert_eq!(
            decide(&alert(Some("REF123"), Some(100_000)), &open),
            MatchDecision::Review(Some(id))
        );
    }

    #[test]
    fn unknown_reference_stays_unmatched() {
        let open = vec![invoice(Uuid::new_v4(), "REF123", 100_000)];
        assert_eq!(
            decide(&alert(Some("OTHER"), Some(100_000)), &open),
            MatchDecision::NoMatch
        );
    }

    #[test]
    fn amount_alone_goes_to_review_never_confirms() {
        let id = Uuid::new_v4();
        let open = vec![invoice(id, "REF123", 100_000)];
        assert_eq!(
            decide(&alert(None, Some(100_000)), &open),
            MatchDecision::Review(Some(id))
        );
    }

    #[test]
    fn nothing_matching_stays_unmatched() {
        let open = vec![invoice(Uuid::new_v4(), "REF123", 50_000)];
        assert_eq!(
            decide(&alert(None, Some(100_000)), &open),
            MatchDecision::NoMatch
        );
    }
}
