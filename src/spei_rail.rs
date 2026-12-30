//! Mexico SPEI by CLABE (feature `fiat`): bank details plus a
//! unique reference, NOT a QR build. CoDi QR generation is
//! parked with evidence: Banxico releases the CoDi format only
//! under a confidentiality agreement, for certified charging
//! software, so no SweepRoute-generated code may be labelled a
//! CoDi QR (research `spei-egypt-latam-gulf.md` section 1.4).
//!
//! Library-first accounting: no `clabe` crate exists on
//! crates.io, and the one `spei` crate is a day-old CEP reader
//! (a different job), REJECTED in the research. CLABE
//! validation is therefore SPEC-ONLY: the check-digit algorithm
//! is about fifteen lines from Banxico Circular 12/2018,
//! Annex 4, and the research's three worked examples are
//! pinned as test vectors. The 7-digit numeric reference is
//! derived with `sha2` (already in the tree) from the invoice
//! id, deterministically.
//!
//! Confirmation model is unchanged: the payer submits the
//! reference he used (a claim, never proof), and only the
//! account owner confirms, from his own bank app or
//! statement. No statement matcher is claimed for SPEI.

use sha2::{Digest, Sha256};

use crate::sepa_rail::{RailAccountScope, VerificationState};

#[cfg(test)]
mod tests;

/// Honest fee label for SPEI, verbatim in the API and the
/// dashboard.
pub const SPEI_FEE_REALITY: &str = "SPEI: free. There is no sales commission on a SPEI transfer into the operator's own account and the full amount reaches the account.";

/// The instruction line about the tracking key: it is created
/// by the payer's bank, never by SweepRoute or the payer.
pub const SPEI_TRACKING_KEY_NOTE: &str = "The tracking key (clave de rastreo) is created by your bank when you send; nobody may ask you to invent one.";

/// The instruction line about the beneficiary name, per
/// Banxico's own guidance to payers.
pub const SPEI_NAME_CHECK_NOTE: &str = "Before you confirm, check that the beneficiary name your bank app shows matches the name on this instruction.";

/// Validate an 18-digit CLABE, including the Banxico check
/// digit: weights 3, 7, 1 repeating over the first 17 digits,
/// keep only the last digit of each product, sum them, and
/// the check digit is (10 - (sum mod 10)) mod 10.
///
/// A passing check digit proves only that the digits are
/// consistent; it does not prove the account exists, is open,
/// or belongs to the named person.
///
/// # Errors
/// Returns a clear message for a malformed CLABE or a check
/// digit mismatch.
pub fn validate_clabe(clabe: &str) -> Result<(), String> {
    let bytes = clabe.as_bytes();
    if bytes.len() != 18 || !bytes.iter().all(u8::is_ascii_digit) {
        return Err("a CLABE is exactly 18 digits".to_string());
    }
    let weights = [3u32, 7, 1];
    let mut sum: u32 = 0;
    for (index, byte) in bytes[..17].iter().enumerate() {
        let digit = u32::from(byte - b'0');
        sum += (digit * weights[index % 3]) % 10;
    }
    let check = (10 - (sum % 10)) % 10;
    let given = u32::from(bytes[17] - b'0');
    if check == given {
        Ok(())
    } else {
        Err(format!(
            "CLABE check digit mismatch: the first 17 digits give {check}, the CLABE carries {given}"
        ))
    }
}

/// Derive the per-invoice SPEI numeric reference: exactly 7
/// digits, deterministic for the invoice id. SPEI's numeric
/// reference field holds at most 7 digits, so a long invoice
/// key cannot ride there; matching on this rail is this
/// reference plus the exact amount (the research's stated
/// consequence).
#[must_use]
pub fn spei_numeric_reference(invoice_id: &str) -> String {
    let digest = Sha256::digest(invoice_id.as_bytes());
    let mut head = [0u8; 8];
    head.copy_from_slice(&digest[..8]);
    let value = u64::from_be_bytes(head) % 10_000_000;
    format!("{value:07}")
}

/// The human-readable payment concept (concepto del pago) for
/// one invoice: at most 40 characters, as SPEI requires.
#[must_use]
pub fn spei_concept(invoice_id: &str) -> String {
    let concept = format!("Invoice {invoice_id}");
    concept.chars().take(40).collect()
}

/// One SPEI payment instruction: everything the payer needs,
/// and nothing he must invent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpeiInstruction {
    pub clabe: String,
    pub beneficiary_name: String,
    pub amount_text: String,
    pub numeric_reference: String,
    pub concept: String,
}

/// A registered SPEI account: the CLABE and beneficiary name
/// the operator or merchant holds at his Mexican bank, plus
/// the honest verification state. Registration records an
/// account that already exists; the node issues nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpeiRegistration {
    clabe: String,
    beneficiary_name: String,
    scope: RailAccountScope,
    verification: VerificationState,
}

impl SpeiRegistration {
    /// Register a SPEI account at operator scope. Starts
    /// `unverified`, always.
    ///
    /// # Errors
    /// Returns a message for an invalid CLABE or an empty
    /// beneficiary name.
    pub fn register(clabe: &str, beneficiary_name: &str) -> Result<Self, String> {
        Self::register_scoped(clabe, beneficiary_name, RailAccountScope::Operator)
    }

    /// Register a SPEI account at an explicit scope.
    ///
    /// # Errors
    /// Returns a message for an invalid CLABE or an empty
    /// beneficiary name.
    pub fn register_scoped(
        clabe: &str,
        beneficiary_name: &str,
        scope: RailAccountScope,
    ) -> Result<Self, String> {
        validate_clabe(clabe)?;
        let name = beneficiary_name.trim();
        if name.is_empty() {
            return Err("the beneficiary name is required".to_string());
        }
        Ok(Self {
            clabe: clabe.to_string(),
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

    /// The registered CLABE.
    #[must_use]
    pub fn clabe(&self) -> &str {
        &self.clabe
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

    /// The payment instruction for one invoice.
    ///
    /// # Errors
    /// Returns a message for an invalid amount.
    pub fn instruction_for(
        &self,
        invoice_id: &str,
        amount_text: &str,
    ) -> Result<SpeiInstruction, String> {
        crate::europe_rails::validate_amount_text(amount_text)?;
        Ok(SpeiInstruction {
            clabe: self.clabe.clone(),
            beneficiary_name: self.beneficiary_name.clone(),
            amount_text: amount_text.to_string(),
            numeric_reference: spei_numeric_reference(invoice_id),
            concept: spei_concept(invoice_id),
        })
    }
}

/// Choose the registration for one payment: the merchant's
/// own account first, otherwise the operator's. Mirrors the
/// KHQR and EMVCo selection rule.
#[must_use]
pub fn select_registration<'a>(
    registrations: &'a [SpeiRegistration],
    merchant_id: Option<&str>,
) -> Option<&'a SpeiRegistration> {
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
