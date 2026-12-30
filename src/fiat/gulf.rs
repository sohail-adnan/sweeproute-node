//! Gulf alias pack store slice of the fiat route state
//! (feature `fiat`): registrations and tracked payments
//! for the four Gulf rails (`src/gulf_rail.rs`). Split
//! out of `super` for the file cap, following the `khqr`
//! submodule pattern. Confirmation states are the shared
//! EMVCo rail states: a payer reference is a claim, and
//! only the account owner confirms.

use super::FiatRouteState;
use crate::gulf_rail::{GulfRail, GulfRegistration};

/// One tracked Gulf payment: the merchant the invoice
/// belongs to (if any), the scope of the account chosen
/// for the invoice, the rail and the address the
/// instruction named, and its confirmation state. The
/// account owner confirms: the operator for an
/// operator-scope account, the merchant himself for a
/// merchant-scope account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GulfPaymentRecord {
    /// The merchant the invoice belongs to, when it has one.
    pub merchant_id: Option<String>,
    /// The scope of the Gulf account chosen for this invoice.
    pub account_scope: crate::sepa_rail::RailAccountScope,
    /// The rail's wire name (aani, fawran, wamd, sarie).
    pub rail: String,
    /// The rail's currency code.
    pub currency: String,
    /// The address form (tag, mobile, alias, national_id,
    /// email, unified_number, iban).
    pub address_form: String,
    /// The address value, exactly as registered.
    pub address_value: String,
    /// Fiat amount in minor units, when the instruction
    /// carried one (fils for KWD, at the rail's scale).
    pub amount_minor: Option<i64>,
    /// Reference to the stored FX rate for this invoice,
    /// when one was stored.
    pub fx_rate_ref: Option<String>,
    /// The confirmation state machine.
    pub state: crate::emvco_rails::RailPaymentState,
}

impl FiatRouteState {
    /// Add a Gulf registration (starts unverified with
    /// the bank terms not on file; the registration
    /// constructor enforces that).
    pub fn add_gulf_registration(&mut self, registration: GulfRegistration) -> &GulfRegistration {
        let index = self.gulf_registrations.len();
        self.gulf_registrations.push(registration);
        &self.gulf_registrations[index]
    }

    /// All Gulf registrations, for scope selection.
    #[must_use]
    pub fn gulf_registrations(&self) -> &[GulfRegistration] {
        &self.gulf_registrations
    }

    /// The operator-scope Gulf registration for one rail,
    /// if any.
    #[must_use]
    pub fn gulf_registration(&self, rail: GulfRail) -> Option<&GulfRegistration> {
        self.gulf_registrations.iter().find(|r| {
            r.rail() == rail && r.scope() == &crate::sepa_rail::RailAccountScope::Operator
        })
    }

    /// Mutably access the operator-scope Gulf
    /// registration for one rail, if any.
    pub fn gulf_registration_mut(&mut self, rail: GulfRail) -> Option<&mut GulfRegistration> {
        self.gulf_registrations.iter_mut().find(|r| {
            r.rail() == rail && r.scope() == &crate::sepa_rail::RailAccountScope::Operator
        })
    }

    /// Mutably access the merchant-scope Gulf
    /// registration for one rail and merchant, if any.
    pub fn merchant_gulf_registration_mut(
        &mut self,
        rail: GulfRail,
        merchant_id: &str,
    ) -> Option<&mut GulfRegistration> {
        let scope = crate::sepa_rail::RailAccountScope::Merchant(merchant_id.to_string());
        self.gulf_registrations
            .iter_mut()
            .find(|r| r.rail() == rail && r.scope() == &scope)
    }

    /// Start tracking a Gulf payment in the `awaiting`
    /// state.
    pub fn start_gulf_payment(
        &mut self,
        invoice_id: &str,
        merchant_id: Option<String>,
        account_scope: crate::sepa_rail::RailAccountScope,
        rail: GulfRail,
        address_form: String,
        address_value: String,
        amount_minor: Option<i64>,
        fx_rate_ref: Option<String>,
    ) {
        self.gulf_payments.insert(
            invoice_id.to_string(),
            GulfPaymentRecord {
                merchant_id,
                account_scope,
                rail: rail.wire_name().to_string(),
                currency: rail.currency().to_string(),
                address_form,
                address_value,
                amount_minor,
                fx_rate_ref,
                state: crate::emvco_rails::RailPaymentState::Awaiting,
            },
        );
    }

    /// The tracked record of a Gulf payment.
    #[must_use]
    pub fn gulf_payment(&self, invoice_id: &str) -> Option<&GulfPaymentRecord> {
        self.gulf_payments.get(invoice_id)
    }

    /// Mutably access a tracked Gulf payment record.
    pub fn gulf_payment_mut(&mut self, invoice_id: &str) -> Option<&mut GulfPaymentRecord> {
        self.gulf_payments.get_mut(invoice_id)
    }
}
