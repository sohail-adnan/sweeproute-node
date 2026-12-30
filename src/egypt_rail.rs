//! Egypt IPN / InstaPay (feature `fiat`): bank details plus
//! a reference, reusing the details-plus-reference
//! presentation the SPEI packet built. There is NO InstaPay
//! merchant QR standard (the InstaPay QR is personal-only;
//! Egyptian merchant QRs belong to the separate wallet
//! system), so this rail generates no QR and labels none.
//!
//! Library-first accounting: the `egypay` crate (0.3.2) is a
//! gateway checkout layer, the wrong layer, REJECTED in the
//! research. IPA format rules (character set, case, length)
//! are NOT published by the Central Bank of Egypt or
//! InstaPay in any public source, so the node stores and
//! shows the IPA exactly as entered and enforces NO invented
//! validation: the only IPA rule is the research's safe rule
//! (it ends in `@instapay` and the part before the `@` is
//! non-empty; case is never changed). Egyptian IBANs are
//! validated with the `sepa` crate, as the other rails do.
//!
//! Confirmation model is unchanged: the payer submits the
//! reference he used (a claim, never proof), and only the
//! account owner confirms, from his own bank app.

use crate::sepa_rail::{RailAccountScope, VerificationState};

#[cfg(test)]
mod tests;

/// The exact researched fee label for this rail, verbatim in
/// the API and the dashboard. Receiving is never charged;
/// sending stopped being free on 1 April 2025, so the word
/// "free" never appears alone for this rail.
pub const EGYPT_FEE_REALITY: &str = "The sender pays 0.1% of the amount (minimum EGP 0.50, maximum EGP 20). The receiver pays nothing.";

/// The network limits, shown as applied by the payer's bank.
pub const EGYPT_LIMIT_NOTE: &str = "The payer's bank applies the network limits: EGP 70,000 per transaction, EGP 120,000 per day and EGP 400,000 per month.";

/// How an IPA is reached in the current InstaPay app.
pub const EGYPT_IPA_NOTE: &str = "Since InstaPay app version 1.11.0 an IPA is reached by a QR code, a payment link or a saved favourite; it cannot be typed by hand. A mobile number, account number or IBAN can be typed.";

/// One Egypt payment address, in any of the forms InstaPay
/// accepts. The value is stored exactly as entered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EgyptAddress {
    /// Instant Payment Address, `name@instapay`.
    Ipa(String),
    /// The Egyptian mobile number registered at the bank
    /// (also how a Meeza wallet is addressed).
    Mobile(String),
    /// The ordinary bank account number.
    AccountNumber(String),
    /// An Egyptian IBAN (29 characters, EG).
    Iban(String),
}

impl EgyptAddress {
    /// The wire name of the address form.
    #[must_use]
    pub fn form_name(&self) -> &'static str {
        match self {
            Self::Ipa(_) => "ipa",
            Self::Mobile(_) => "mobile",
            Self::AccountNumber(_) => "account",
            Self::Iban(_) => "iban",
        }
    }

    /// The address value, exactly as entered.
    #[must_use]
    pub fn value(&self) -> &str {
        match self {
            Self::Ipa(v) | Self::Mobile(v) | Self::AccountNumber(v) | Self::Iban(v) => v,
        }
    }

    /// Build an address from a form name and a value,
    /// applying only the researched rules: the IPA safe rule
    /// (ends in `@instapay`, non-empty name part, case never
    /// changed, no invented character or length rule), the
    /// EG IBAN shape with the `sepa` crate's check, and
    /// non-empty values for the other forms.
    ///
    /// # Errors
    /// Returns a clear message for an unknown form or a
    /// value outside the researched rules.
    pub fn from_form(form: &str, value: &str) -> Result<Self, String> {
        let value = value.trim();
        match form {
            "ipa" => {
                let lower = value.to_lowercase();
                let Some(name) = lower.strip_suffix("@instapay") else {
                    return Err("an IPA ends in @instapay".to_string());
                };
                if name.is_empty() || name.contains('@') {
                    return Err("an IPA is a non-empty name followed by @instapay".to_string());
                }
                Ok(Self::Ipa(value.to_string()))
            }
            "mobile" => {
                if value.is_empty() || !value.chars().all(|c| c.is_ascii_digit() || c == '+') {
                    return Err("a mobile number is digits, optionally starting with +".to_string());
                }
                Ok(Self::Mobile(value.to_string()))
            }
            "account" => {
                if value.is_empty() {
                    return Err("an account number is required".to_string());
                }
                Ok(Self::AccountNumber(value.to_string()))
            }
            "iban" => {
                if value.len() != 29 || !value.starts_with("EG") {
                    return Err("an Egyptian IBAN is 29 characters starting with EG".to_string());
                }
                sepa::validate_iban(value).map_err(|e| format!("IBAN is not valid: {e}"))?;
                Ok(Self::Iban(value.to_string()))
            }
            other => Err(format!(
                "unknown Egypt address form '{other}' (accepted: ipa, mobile, account, iban)"
            )),
        }
    }
}

/// One IPN payment instruction: everything the payer needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EgyptInstruction {
    pub address: EgyptAddress,
    pub beneficiary_name: String,
    pub amount_text: String,
    pub reference: String,
}

/// A registered Egypt IPN account: one payment address and
/// the beneficiary name the bank holds, plus the honest
/// verification state. Registration records an address that
/// already exists; the node issues nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EgyptRegistration {
    address: EgyptAddress,
    beneficiary_name: String,
    scope: RailAccountScope,
    verification: VerificationState,
}

impl EgyptRegistration {
    /// Register an IPN account at operator scope. Starts
    /// `unverified`, always.
    ///
    /// # Errors
    /// Returns a message for a bad address or an empty
    /// beneficiary name.
    pub fn register(address: EgyptAddress, beneficiary_name: &str) -> Result<Self, String> {
        Self::register_scoped(address, beneficiary_name, RailAccountScope::Operator)
    }

    /// Register an IPN account at an explicit scope.
    ///
    /// # Errors
    /// Returns a message for an empty beneficiary name.
    pub fn register_scoped(
        address: EgyptAddress,
        beneficiary_name: &str,
        scope: RailAccountScope,
    ) -> Result<Self, String> {
        let name = beneficiary_name.trim();
        if name.is_empty() {
            return Err("the beneficiary name is required".to_string());
        }
        Ok(Self {
            address,
            beneficiary_name: name.to_string(),
            scope,
            verification: VerificationState::Unverified,
        })
    }

    /// Record the operator's attestation for this
    /// registration.
    pub fn mark_verified_by_operator(&mut self) {
        self.verification = VerificationState::Verified;
    }

    /// The registered payment address.
    #[must_use]
    pub fn address(&self) -> &EgyptAddress {
        &self.address
    }

    /// The registered beneficiary name.
    #[must_use]
    pub fn beneficiary_name(&self) -> &str {
        &self.beneficiary_name
    }

    /// The scope this account was registered at.
    #[must_use]
    pub fn scope(&self) -> &RailAccountScope {
        &self.scope
    }

    /// The honest verification state.
    #[must_use]
    pub fn verification(&self) -> VerificationState {
        self.verification
    }

    /// The payment instruction for one invoice. The invoice
    /// reference rides as the reference the payer quotes
    /// back with his claim.
    ///
    /// # Errors
    /// Returns a message for an invalid amount.
    pub fn instruction_for(
        &self,
        invoice_id: &str,
        amount_text: &str,
    ) -> Result<EgyptInstruction, String> {
        crate::europe_rails::validate_amount_text(amount_text)?;
        Ok(EgyptInstruction {
            address: self.address.clone(),
            beneficiary_name: self.beneficiary_name.clone(),
            amount_text: amount_text.to_string(),
            reference: invoice_id.to_string(),
        })
    }
}

/// Choose the registration for one payment: the merchant's
/// own account first, otherwise the operator's. Mirrors the
/// KHQR and EMVCo selection rule.
#[must_use]
pub fn select_registration<'a>(
    registrations: &'a [EgyptRegistration],
    merchant_id: Option<&str>,
) -> Option<&'a EgyptRegistration> {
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
