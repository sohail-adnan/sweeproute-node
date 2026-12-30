//! Egypt IPN store slice of the fiat route state (feature
//! `fiat`): registrations and tracked payments for the
//! Egypt rail (`src/egypt_rail.rs`). Split out of `super`
//! for the file cap, following the `khqr` submodule
//! pattern. Confirmation states are the shared EMVCo rail
//! states: a payer reference is a claim, and only the
//! account owner confirms.

use super::FiatRouteState;
use crate::egypt_rail::EgyptRegistration;

/// One tracked Egypt payment: the merchant the invoice
/// belongs to (if any), the scope of the account chosen
/// for the invoice, the address the instruction named, and
/// its confirmation state. The account owner confirms: the
/// operator for an operator-scope account, the merchant
/// himself for a merchant-scope account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EgyptPaymentRecord {
    /// The merchant the invoice belongs to, when it has one.
    pub merchant_id: Option<String>,
    /// The scope of the IPN account chosen for this invoice.
    pub account_scope: crate::sepa_rail::RailAccountScope,
    /// The address form (ipa, mobile, account, iban).
    pub address_form: String,
    /// The address value, exactly as registered.
    pub address_value: String,
    /// Fiat amount in minor units (piastres), when the
    /// instruction carried one.
    pub amount_minor: Option<i64>,
    /// Reference to the stored FX rate for this invoice,
    /// when one was stored.
    pub fx_rate_ref: Option<String>,
    /// The confirmation state machine.
    pub state: crate::emvco_rails::RailPaymentState,
}

impl FiatRouteState {
    /// Add an Egypt registration (starts unverified; the
    /// registration constructor enforces that).
    pub fn add_egypt_registration(
        &mut self,
        registration: EgyptRegistration,
    ) -> &EgyptRegistration {
        let index = self.egypt_registrations.len();
        self.egypt_registrations.push(registration);
        &self.egypt_registrations[index]
    }

    /// All Egypt registrations, for scope selection.
    #[must_use]
    pub fn egypt_registrations(&self) -> &[EgyptRegistration] {
        &self.egypt_registrations
    }

    /// The operator-scope Egypt registration, if any.
    #[must_use]
    pub fn egypt_registration(&self) -> Option<&EgyptRegistration> {
        self.egypt_registrations
            .iter()
            .find(|r| r.scope() == &crate::sepa_rail::RailAccountScope::Operator)
    }

    /// Start tracking an Egypt payment in the `awaiting`
    /// state.
    pub fn start_egypt_payment(
        &mut self,
        invoice_id: &str,
        merchant_id: Option<String>,
        account_scope: crate::sepa_rail::RailAccountScope,
        address_form: String,
        address_value: String,
        amount_minor: Option<i64>,
        fx_rate_ref: Option<String>,
    ) {
        self.egypt_payments.insert(
            invoice_id.to_string(),
            EgyptPaymentRecord {
                merchant_id,
                account_scope,
                address_form,
                address_value,
                amount_minor,
                fx_rate_ref,
                state: crate::emvco_rails::RailPaymentState::Awaiting,
            },
        );
    }

    /// The tracked record of an Egypt payment.
    #[must_use]
    pub fn egypt_payment(&self, invoice_id: &str) -> Option<&EgyptPaymentRecord> {
        self.egypt_payments.get(invoice_id)
    }

    /// Mutably access a tracked Egypt payment record.
    pub fn egypt_payment_mut(&mut self, invoice_id: &str) -> Option<&mut EgyptPaymentRecord> {
        self.egypt_payments.get_mut(invoice_id)
    }
}
