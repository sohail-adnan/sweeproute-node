//! Europe pack store slice of the fiat route state (feature
//! `fiat`): registrations and tracked payments for the four
//! Europe rails (`src/europe_rails.rs`). Split out of `super`
//! for the file cap, following the `khqr` submodule pattern.
//! Confirmation states are the shared EMVCo rail states: a
//! payer reference is a claim, and only the account owner
//! confirms.

use super::FiatRouteState;
use crate::europe_rails::{EuropeRailKind, EuropeRegistration};

/// One tracked Europe payment: the rail kind, the merchant the
/// invoice belongs to (if any), the scope of the account chosen
/// for the invoice, the built payload, and its confirmation
/// state. The account owner confirms: the operator for an
/// operator-scope account, the merchant himself for a
/// merchant-scope account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EuropePaymentRecord {
    /// Which Europe rail this payment belongs to.
    pub kind: EuropeRailKind,
    /// The merchant the invoice belongs to, when it has one.
    pub merchant_id: Option<String>,
    /// The scope of the account chosen for this invoice
    /// (merchant's own if registered, otherwise operator's).
    pub account_scope: crate::sepa_rail::RailAccountScope,
    /// The built payload (SPAYD string, PAY by square code,
    /// UPN record or ZBP string).
    pub payload: String,
    /// The invoice reference the payload carries.
    pub reference: String,
    /// Fiat amount in minor units, when the payload carried
    /// one. Carried into the confirmation record for the
    /// operator fee pull.
    pub amount_minor: Option<i64>,
    /// Currency code of the payment (the registration's
    /// currency, or the rail's home currency).
    pub currency: String,
    /// Reference to the stored FX rate for this invoice, when
    /// one was stored.
    pub fx_rate_ref: Option<String>,
    /// The confirmation state machine.
    pub state: crate::emvco_rails::RailPaymentState,
}

impl FiatRouteState {
    /// Add a Europe registration (starts unverified; the
    /// registration constructors enforce that).
    pub fn add_europe_registration(
        &mut self,
        registration: EuropeRegistration,
    ) -> &EuropeRegistration {
        let index = self.europe_registrations.len();
        self.europe_registrations.push(registration);
        &self.europe_registrations[index]
    }

    /// All Europe registrations of one rail kind, for scope
    /// selection.
    #[must_use]
    pub fn europe_registrations(&self, kind: EuropeRailKind) -> Vec<&EuropeRegistration> {
        self.europe_registrations
            .iter()
            .filter(|r| r.kind() == kind)
            .collect()
    }

    /// The operator-scope Europe registration of one kind, if
    /// any.
    #[must_use]
    pub fn europe_registration(&self, kind: EuropeRailKind) -> Option<&EuropeRegistration> {
        self.europe_registrations.iter().find(|r| {
            r.kind() == kind && r.scope() == &crate::sepa_rail::RailAccountScope::Operator
        })
    }

    /// Start tracking a Europe payment in the `awaiting` state.
    #[allow(clippy::too_many_arguments)]
    pub fn start_europe_payment(
        &mut self,
        invoice_id: &str,
        kind: EuropeRailKind,
        merchant_id: Option<String>,
        account_scope: crate::sepa_rail::RailAccountScope,
        payload: String,
        reference: String,
        amount_minor: Option<i64>,
        currency: String,
        fx_rate_ref: Option<String>,
    ) {
        self.europe_payments.insert(
            invoice_id.to_string(),
            EuropePaymentRecord {
                kind,
                merchant_id,
                account_scope,
                payload,
                reference,
                amount_minor,
                currency,
                fx_rate_ref,
                state: crate::emvco_rails::RailPaymentState::Awaiting,
            },
        );
    }

    /// The tracked record of a Europe payment.
    #[must_use]
    pub fn europe_payment(&self, invoice_id: &str) -> Option<&EuropePaymentRecord> {
        self.europe_payments.get(invoice_id)
    }

    /// Mutably access a tracked Europe payment record.
    pub fn europe_payment_mut(&mut self, invoice_id: &str) -> Option<&mut EuropePaymentRecord> {
        self.europe_payments.get_mut(invoice_id)
    }
}
