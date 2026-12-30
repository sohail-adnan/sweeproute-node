//! KHQR store slice of the fiat route state (feature
//! `fiat`): registrations and tracked payments for the
//! Cambodia KHQR rail (`src/khqr_rail.rs`). Split out of
//! `super` for the file cap, following the `upi` submodule
//! pattern. Confirmation states are the shared EMVCo rail
//! states: a payer reference is a claim, and only the
//! account owner confirms.

use super::FiatRouteState;
use crate::khqr_rail::{KhqrCurrency, KhqrError, KhqrRegistration};

/// One tracked KHQR payment: the merchant the invoice
/// belongs to (if any), the scope of the Bakong account
/// chosen for the invoice, and its confirmation state. The
/// account owner confirms: the operator for an
/// operator-scope account, the merchant himself for a
/// merchant-scope account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KhqrPaymentRecord {
    /// The merchant the invoice belongs to, when it has one.
    /// Carried so the confirmation record can name merchant +
    /// invoice for the operator fee-wallet deduction.
    pub merchant_id: Option<String>,
    /// The scope of the Bakong account chosen for this
    /// invoice (merchant's own if registered, otherwise
    /// operator's).
    pub account_scope: crate::sepa_rail::RailAccountScope,
    /// Fiat amount in minor units, when the payload carried
    /// one (whole riels for KHR, cents for USD). Carried
    /// into the confirmation record for the operator fee
    /// pull.
    pub amount_minor: Option<i64>,
    /// ISO 4217 alphabetic currency of the payment.
    pub currency: &'static str,
    /// Reference to the stored FX rate for this invoice,
    /// when one was stored. The fiat fee is pulled at this
    /// stored rate, never at a live rate.
    pub fx_rate_ref: Option<String>,
    /// The confirmation state machine.
    pub state: crate::emvco_rails::RailPaymentState,
}

impl FiatRouteState {
    /// Register a Bakong identity at a scope (starts
    /// unverified). Merchant scope is keyed by the
    /// merchant's tenant id from the caller's session
    /// claims.
    ///
    /// # Errors
    /// Returns [`KhqrError`] for a bad Bakong account ID or
    /// a merchant ID mismatch for the account kind.
    pub fn register_khqr_scoped(
        &mut self,
        account_id: &str,
        kind: crate::khqr_rail::KhqrAccountKind,
        merchant_id: Option<&str>,
        acquiring_bank: Option<&str>,
        currency: KhqrCurrency,
        scope: crate::sepa_rail::RailAccountScope,
    ) -> Result<&KhqrRegistration, KhqrError> {
        let registration = KhqrRegistration::register_scoped(
            account_id,
            kind,
            merchant_id,
            acquiring_bank,
            currency,
            scope,
        )?;
        let index = self.khqr_registrations.len();
        self.khqr_registrations.push(registration);
        Ok(&self.khqr_registrations[index])
    }

    /// Register a Bakong identity at operator scope.
    ///
    /// # Errors
    /// Returns [`KhqrError`] for a bad Bakong account ID or
    /// a merchant ID mismatch for the account kind.
    pub fn register_khqr(
        &mut self,
        account_id: &str,
        kind: crate::khqr_rail::KhqrAccountKind,
        merchant_id: Option<&str>,
        acquiring_bank: Option<&str>,
        currency: KhqrCurrency,
    ) -> Result<&KhqrRegistration, KhqrError> {
        self.register_khqr_scoped(
            account_id,
            kind,
            merchant_id,
            acquiring_bank,
            currency,
            crate::sepa_rail::RailAccountScope::Operator,
        )
    }

    /// All KHQR registrations, for scope selection.
    #[must_use]
    pub fn khqr_registrations(&self) -> &[KhqrRegistration] {
        &self.khqr_registrations
    }

    /// The operator-scope KHQR registration, if any.
    #[must_use]
    pub fn khqr_registration(&self) -> Option<&KhqrRegistration> {
        self.khqr_registrations.iter().find(|registration| {
            registration.scope() == &crate::sepa_rail::RailAccountScope::Operator
        })
    }

    /// Start tracking a KHQR payment in the `awaiting`
    /// state.
    pub fn start_khqr_payment(
        &mut self,
        invoice_id: &str,
        merchant_id: Option<String>,
        account_scope: crate::sepa_rail::RailAccountScope,
        amount_minor: Option<i64>,
        currency: KhqrCurrency,
        fx_rate_ref: Option<String>,
    ) {
        self.khqr_payments.insert(
            invoice_id.to_string(),
            KhqrPaymentRecord {
                merchant_id,
                account_scope,
                amount_minor,
                currency: currency.as_str(),
                fx_rate_ref,
                state: crate::emvco_rails::RailPaymentState::Awaiting,
            },
        );
    }

    /// The tracked record of a KHQR payment.
    #[must_use]
    pub fn khqr_payment(&self, invoice_id: &str) -> Option<&KhqrPaymentRecord> {
        self.khqr_payments.get(invoice_id)
    }

    /// Mutably access a tracked KHQR payment record.
    pub fn khqr_payment_mut(&mut self, invoice_id: &str) -> Option<&mut KhqrPaymentRecord> {
        self.khqr_payments.get_mut(invoice_id)
    }
}
