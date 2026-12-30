//! SPEI store slice of the fiat route state (feature
//! `fiat`): registrations and tracked payments for the
//! Mexico SPEI rail (`src/spei_rail.rs`). Split out of
//! `super` for the file cap, following the `khqr` submodule
//! pattern. Confirmation states are the shared EMVCo rail
//! states: a payer reference is a claim, and only the
//! account owner confirms.

use super::FiatRouteState;
use crate::spei_rail::SpeiRegistration;

/// One tracked SPEI payment: the merchant the invoice
/// belongs to (if any), the scope of the account chosen for
/// the invoice, the derived 7-digit numeric reference, and
/// its confirmation state. The account owner confirms: the
/// operator for an operator-scope account, the merchant
/// himself for a merchant-scope account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpeiPaymentRecord {
    /// The merchant the invoice belongs to, when it has one.
    pub merchant_id: Option<String>,
    /// The scope of the SPEI account chosen for this invoice.
    pub account_scope: crate::sepa_rail::RailAccountScope,
    /// The beneficiary CLABE the instruction named.
    pub clabe: String,
    /// The derived 7-digit numeric reference for this
    /// invoice.
    pub numeric_reference: String,
    /// Fiat amount in minor units (centavos), when the
    /// instruction carried one.
    pub amount_minor: Option<i64>,
    /// Reference to the stored FX rate for this invoice,
    /// when one was stored.
    pub fx_rate_ref: Option<String>,
    /// The confirmation state machine.
    pub state: crate::emvco_rails::RailPaymentState,
}

impl FiatRouteState {
    /// Add a SPEI registration (starts unverified; the
    /// registration constructor enforces that).
    pub fn add_spei_registration(&mut self, registration: SpeiRegistration) -> &SpeiRegistration {
        let index = self.spei_registrations.len();
        self.spei_registrations.push(registration);
        &self.spei_registrations[index]
    }

    /// All SPEI registrations, for scope selection.
    #[must_use]
    pub fn spei_registrations(&self) -> &[SpeiRegistration] {
        &self.spei_registrations
    }

    /// The operator-scope SPEI registration, if any.
    #[must_use]
    pub fn spei_registration(&self) -> Option<&SpeiRegistration> {
        self.spei_registrations
            .iter()
            .find(|r| r.scope() == &crate::sepa_rail::RailAccountScope::Operator)
    }

    /// Start tracking a SPEI payment in the `awaiting`
    /// state.
    pub fn start_spei_payment(
        &mut self,
        invoice_id: &str,
        merchant_id: Option<String>,
        account_scope: crate::sepa_rail::RailAccountScope,
        clabe: String,
        numeric_reference: String,
        amount_minor: Option<i64>,
        fx_rate_ref: Option<String>,
    ) {
        self.spei_payments.insert(
            invoice_id.to_string(),
            SpeiPaymentRecord {
                merchant_id,
                account_scope,
                clabe,
                numeric_reference,
                amount_minor,
                fx_rate_ref,
                state: crate::emvco_rails::RailPaymentState::Awaiting,
            },
        );
    }

    /// The tracked record of a SPEI payment.
    #[must_use]
    pub fn spei_payment(&self, invoice_id: &str) -> Option<&SpeiPaymentRecord> {
        self.spei_payments.get(invoice_id)
    }

    /// Mutably access a tracked SPEI payment record.
    pub fn spei_payment_mut(&mut self, invoice_id: &str) -> Option<&mut SpeiPaymentRecord> {
        self.spei_payments.get_mut(invoice_id)
    }
}
