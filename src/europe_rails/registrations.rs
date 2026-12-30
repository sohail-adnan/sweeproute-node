//! Europe rail registrations: one per rail, held in the fiat
//! route state exactly like the KHQR rail registrations.
//! Split out of `super` for the file cap.

use super::{
    amount_text_to_minor_for, build_paybysquare_payload, build_spayd_payload, build_upn_record,
    build_zbp_payload, zbp_text, EuropeRailKind, PayBySquarePayment, SpaydPayment, UpnPayment,
    ZbpPayment,
};
use crate::sepa_rail::{OperatorAttestation, RailAccountScope, VerificationState};

/// A registered Czech SPAYD account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpaydRegistration {
    account_iban: String,
    bic: Option<String>,
    recipient_name: Option<String>,
    currency: String,
    scope: RailAccountScope,
    verification: VerificationState,
}

impl SpaydRegistration {
    /// Register a SPAYD account at an explicit scope. Starts
    /// `unverified`, always.
    ///
    /// # Errors
    /// Returns a message for an invalid IBAN or currency.
    pub fn register_scoped(
        account_iban: &str,
        bic: Option<&str>,
        recipient_name: Option<&str>,
        currency: &str,
        scope: RailAccountScope,
    ) -> Result<Self, String> {
        sepa::validate_iban(account_iban).map_err(|e| format!("account IBAN is not valid: {e}"))?;
        if currency.len() != 3 || !currency.bytes().all(|b| b.is_ascii_uppercase()) {
            return Err("currency must be exactly three upper-case letters".to_string());
        }
        Ok(Self {
            account_iban: account_iban.to_string(),
            bic: clean(bic),
            recipient_name: clean(recipient_name),
            currency: currency.to_string(),
            scope,
            verification: VerificationState::Unverified,
        })
    }

    /// The payment for one invoice. A numeric invoice reference
    /// of up to ten digits rides in X-VS, the main reconciliation
    /// field; any other reference rides in MSG.
    pub fn payment_for(&self, amount_text: &str, reference: &str) -> SpaydPayment {
        let numeric = !reference.is_empty() && reference.bytes().all(|b| b.is_ascii_digit());
        let (variable_symbol, message) = if numeric && reference.len() <= 10 {
            (Some(reference.to_string()), None)
        } else if reference.is_empty() {
            (None, None)
        } else {
            (None, Some(reference.to_string()))
        };
        SpaydPayment {
            account_iban: self.account_iban.clone(),
            bic: self.bic.clone(),
            amount_text: amount_text.to_string(),
            currency: self.currency.clone(),
            rf_reference: None,
            variable_symbol,
            constant_symbol: None,
            specific_symbol: None,
            due_date: None,
            message,
            recipient_name: self.recipient_name.clone(),
            instant: false,
        }
    }

    #[must_use]
    pub fn account_iban(&self) -> &str {
        &self.account_iban
    }

    #[must_use]
    pub fn currency(&self) -> &str {
        &self.currency
    }
}

/// A registered Slovak PAY by square account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PayBySquareRegistration {
    iban: String,
    bic: Option<String>,
    beneficiary_name: String,
    currency: String,
    scope: RailAccountScope,
    verification: VerificationState,
}

impl PayBySquareRegistration {
    /// Register a PAY by square account at an explicit scope.
    /// Starts `unverified`, always. The beneficiary name is
    /// required (specification 1.2.0).
    ///
    /// # Errors
    /// Returns a message for an invalid IBAN, currency or a
    /// missing beneficiary name.
    pub fn register_scoped(
        iban: &str,
        bic: Option<&str>,
        beneficiary_name: &str,
        currency: &str,
        scope: RailAccountScope,
    ) -> Result<Self, String> {
        sepa::validate_iban(iban).map_err(|e| format!("IBAN is not valid: {e}"))?;
        if beneficiary_name.trim().is_empty() {
            return Err(
                "beneficiary name is required (PAY by square specification 1.2.0)".to_string(),
            );
        }
        if currency.len() != 3 || !currency.bytes().all(|b| b.is_ascii_uppercase()) {
            return Err("currency must be exactly three upper-case letters".to_string());
        }
        Ok(Self {
            iban: iban.to_string(),
            bic: clean(bic),
            beneficiary_name: beneficiary_name.trim().to_string(),
            currency: currency.to_string(),
            scope,
            verification: VerificationState::Unverified,
        })
    }

    /// The payment for one invoice. A numeric reference of up to
    /// ten digits rides in VariableSymbol; any other reference
    /// rides in OriginatorsReferenceInformation.
    pub fn payment_for(&self, amount_text: &str, reference: &str) -> PayBySquarePayment {
        let numeric = !reference.is_empty() && reference.bytes().all(|b| b.is_ascii_digit());
        let (variable_symbol, originator_reference) = if numeric && reference.len() <= 10 {
            (Some(reference.to_string()), None)
        } else if reference.is_empty() {
            (None, None)
        } else {
            (None, Some(reference.to_string()))
        };
        PayBySquarePayment {
            amount_text: amount_text.to_string(),
            currency: self.currency.clone(),
            due_date: None,
            variable_symbol,
            constant_symbol: None,
            specific_symbol: None,
            originator_reference,
            note: None,
            iban: self.iban.clone(),
            bic: self.bic.clone(),
            beneficiary_name: self.beneficiary_name.clone(),
            beneficiary_address1: None,
            beneficiary_address2: None,
        }
    }

    #[must_use]
    pub fn iban(&self) -> &str {
        &self.iban
    }

    #[must_use]
    pub fn currency(&self) -> &str {
        &self.currency
    }
}

/// A registered Slovenian UPN account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpnRegistration {
    recipient_iban: String,
    recipient_name: String,
    recipient_street: Option<String>,
    recipient_city: Option<String>,
    purpose_code: String,
    scope: RailAccountScope,
    verification: VerificationState,
}

impl UpnRegistration {
    /// Register a UPN account at an explicit scope. Starts
    /// `unverified`, always.
    ///
    /// # Errors
    /// Returns a message for an invalid IBAN or purpose code.
    pub fn register_scoped(
        recipient_iban: &str,
        recipient_name: &str,
        recipient_street: Option<&str>,
        recipient_city: Option<&str>,
        purpose_code: &str,
        scope: RailAccountScope,
    ) -> Result<Self, String> {
        sepa::validate_iban(recipient_iban)
            .map_err(|e| format!("recipient IBAN is not valid: {e}"))?;
        if purpose_code.len() != 4 || !purpose_code.bytes().all(|b| b.is_ascii_uppercase()) {
            return Err("purpose code must be exactly four capital letters".to_string());
        }
        Ok(Self {
            recipient_iban: recipient_iban.to_string(),
            recipient_name: recipient_name.trim().to_string(),
            recipient_street: clean(recipient_street),
            recipient_city: clean(recipient_city),
            purpose_code: purpose_code.to_string(),
            scope,
            verification: VerificationState::Unverified,
        })
    }

    /// The payment for one invoice. The caller supplies the full
    /// SI or RF reference; it also rides as the purpose text, the
    /// field the payer sees, as issuers commonly print it there.
    /// The builder validates the reference.
    pub fn payment_for(&self, amount_minor: Option<u64>, reference: &str) -> UpnPayment {
        UpnPayment {
            payer_name: None,
            payer_street: None,
            payer_city: None,
            amount_minor,
            purpose_code: self.purpose_code.clone(),
            purpose_text: reference.to_string(),
            deadline: None,
            recipient_iban: self.recipient_iban.clone(),
            recipient_reference: reference.to_string(),
            recipient_name: self.recipient_name.clone(),
            recipient_street: self.recipient_street.clone(),
            recipient_city: self.recipient_city.clone(),
        }
    }

    #[must_use]
    pub fn recipient_iban(&self) -> &str {
        &self.recipient_iban
    }
}

/// A registered Polish ZBP account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ZbpRegistration {
    recipient_id: Option<String>,
    account_nrb: String,
    recipient_name: String,
    scope: RailAccountScope,
    verification: VerificationState,
}

impl ZbpRegistration {
    /// Register a ZBP account at an explicit scope. Starts
    /// `unverified`, always.
    ///
    /// # Errors
    /// Returns a message for a malformed NIP, NRB or name.
    pub fn register_scoped(
        recipient_id: Option<&str>,
        account_nrb: &str,
        recipient_name: &str,
        scope: RailAccountScope,
    ) -> Result<Self, String> {
        if let Some(id) = recipient_id {
            if id.len() != 10 || !id.bytes().all(|b| b.is_ascii_digit()) {
                return Err("recipient ID (NIP) must be exactly 10 digits".to_string());
            }
        }
        if account_nrb.len() != 26 || !account_nrb.bytes().all(|b| b.is_ascii_digit()) {
            return Err("account number (NRB) must be exactly 26 digits".to_string());
        }
        zbp_text(recipient_name, 20, "recipient name")?;
        Ok(Self {
            recipient_id: recipient_id.map(str::to_string),
            account_nrb: account_nrb.to_string(),
            recipient_name: recipient_name.to_string(),
            scope,
            verification: VerificationState::Unverified,
        })
    }

    /// The payment for one invoice; the invoice reference rides
    /// in the payment title, the field payers see.
    pub fn payment_for(&self, amount_minor: Option<u64>, title: &str) -> ZbpPayment {
        ZbpPayment {
            recipient_id: self.recipient_id.clone(),
            account_nrb: self.account_nrb.clone(),
            amount_minor,
            recipient_name: self.recipient_name.clone(),
            title: title.to_string(),
        }
    }

    #[must_use]
    pub fn account_nrb(&self) -> &str {
        &self.account_nrb
    }
}

fn clean(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_string)
}

/// One registered Europe account, whichever rail it belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EuropeRegistration {
    Spayd(SpaydRegistration),
    PayBySquare(PayBySquareRegistration),
    Upn(UpnRegistration),
    Zbp(ZbpRegistration),
}

impl OperatorAttestation for EuropeRegistration {
    fn verification_mut(&mut self) -> &mut VerificationState {
        match self {
            Self::Spayd(r) => &mut r.verification,
            Self::PayBySquare(r) => &mut r.verification,
            Self::Upn(r) => &mut r.verification,
            Self::Zbp(r) => &mut r.verification,
        }
    }
}

impl EuropeRegistration {
    #[must_use]
    pub fn kind(&self) -> EuropeRailKind {
        match self {
            Self::Spayd(_) => EuropeRailKind::Spayd,
            Self::PayBySquare(_) => EuropeRailKind::PayBySquare,
            Self::Upn(_) => EuropeRailKind::Upn,
            Self::Zbp(_) => EuropeRailKind::Zbp,
        }
    }

    #[must_use]
    pub fn scope(&self) -> &RailAccountScope {
        match self {
            Self::Spayd(r) => &r.scope,
            Self::PayBySquare(r) => &r.scope,
            Self::Upn(r) => &r.scope,
            Self::Zbp(r) => &r.scope,
        }
    }

    #[must_use]
    pub fn verification(&self) -> VerificationState {
        match self {
            Self::Spayd(r) => r.verification,
            Self::PayBySquare(r) => r.verification,
            Self::Upn(r) => r.verification,
            Self::Zbp(r) => r.verification,
        }
    }

    /// The account identity shown in lists: the IBAN, or the
    /// NRB for the Polish rail.
    #[must_use]
    pub fn account_label(&self) -> &str {
        match self {
            Self::Spayd(r) => r.account_iban(),
            Self::PayBySquare(r) => r.iban(),
            Self::Upn(r) => r.recipient_iban(),
            Self::Zbp(r) => r.account_nrb(),
        }
    }

    /// The currency code carried on payment records for the fee
    /// pull: the registered currency where the rail has one,
    /// otherwise the rail's home currency.
    #[must_use]
    pub fn currency(&self) -> &str {
        match self {
            Self::Spayd(r) => r.currency(),
            Self::PayBySquare(r) => r.currency(),
            Self::Upn(_) => "EUR",
            Self::Zbp(_) => "PLN",
        }
    }

    /// Build the payload for one invoice on this registration.
    /// `reference` is the invoice reference (for UPN, the full SI
    /// or RF reference; for ZBP, the payment title).
    ///
    /// # Errors
    /// Returns the rail builder's error.
    pub fn payload_for(
        &self,
        amount_text: Option<&str>,
        reference: &str,
    ) -> Result<String, String> {
        match self {
            Self::Spayd(r) => {
                let amount =
                    amount_text.ok_or_else(|| "SPAYD codes require an amount".to_string())?;
                build_spayd_payload(&r.payment_for(amount, reference))
            }
            Self::PayBySquare(r) => {
                let amount = amount_text
                    .ok_or_else(|| "PAY by square codes require an amount".to_string())?;
                build_paybysquare_payload(&r.payment_for(amount, reference))
            }
            Self::Upn(r) => {
                let minor = amount_text
                    .map(|text| amount_text_to_minor_for(text, 2))
                    .transpose()?;
                build_upn_record(&r.payment_for(minor, reference))
            }
            Self::Zbp(r) => {
                let minor = amount_text
                    .map(|text| amount_text_to_minor_for(text, 2))
                    .transpose()?;
                build_zbp_payload(&r.payment_for(minor, reference))
            }
        }
    }
}

/// Choose the registration for one payment: the merchant's own
/// account first, otherwise the operator's. Mirrors the KHQR and
/// EMVCo selection rule.
#[must_use]
pub fn select_registration<'a>(
    registrations: &'a [EuropeRegistration],
    merchant_id: Option<&str>,
) -> Option<&'a EuropeRegistration> {
    if let Some(merchant) = merchant_id {
        let scope = RailAccountScope::Merchant(merchant.to_string());
        if let Some(found) = registrations.iter().find(|r| r.scope() == &scope) {
            return Some(found);
        }
    }
    registrations
        .iter()
        .find(|r| r.scope() == &RailAccountScope::Operator)
}
