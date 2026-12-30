//! Gulf alias pack (feature `fiat`): Aani (UAE), Fawran
//! (Qatar), WAMD (Kuwait) and sarie (Saudi Arabia), all
//! alias-only, reusing the details-plus-reference
//! presentation the SPEI packet built. No public QR
//! generation specification exists for any of the four
//! (the Aani merchant tag and QR are issued by the
//! merchant's bank or PSP on enrolment; WAMD's terminal
//! QR is a KNET plan, not a live service; the Saudi
//! Unified QR payload is not public), so this pack
//! generates no QR and labels none.
//!
//! Library-first accounting: no crate exists for any of
//! the four schemes' addressing (research, section 5);
//! the address forms are plain input validation, not
//! library work. IBANs are validated with the `sepa`
//! crate, as the other rails do. Amounts: the shared
//! `europe_rails` helpers are two-fraction-digit only,
//! and the Kuwaiti dinar is a three-fraction-digit
//! currency, so the amount check here is parameterised
//! by the rail's fraction digits; the rest of its rules
//! mirror the shared helper exactly.
//!
//! Bank-terms gate: a Gulf rail switches on for an
//! account only after that account holder's bank
//! merchant terms are on file. A registration starts
//! with the terms NOT on file; recording them is an
//! explicit attestation, and building an instruction
//! without them is refused. Aani's price is UNPRICED
//! (the platform is fee-free and the merchant's own bank
//! or PSP sets any fee; no published tariff exists), and
//! it is labelled UNPRICED, never free.
//!
//! Confirmation model is unchanged: the payer submits
//! the reference he used (a claim, never proof), and
//! only the account owner confirms, from his own bank
//! app.

use crate::sepa_rail::{RailAccountScope, VerificationState};

#[cfg(test)]
mod tests;

/// The exact researched Aani fee label, verbatim in the
/// API and the dashboard. Aani is UNPRICED, never "free".
pub const AANI_FEE_REALITY: &str = "Aani the platform is fee-free. Your price is set by your bank or payment service provider. There is no published Aani tariff.";

/// The exact researched Fawran fee label: the sender
/// tariffs at the banks checked, receiving free.
pub const FAWRAN_FEE_REALITY: &str = "The sender pays QAR 0.50 for a transfer up to QAR 1,000 and QAR 2 above that, at the banks checked; transfers within the same bank were free at the banks checked. The receiver pays nothing.";

/// The exact researched WAMD fee label, verbatim from
/// the published bank tariffs.
pub const WAMD_FEE_REALITY: &str = "Free. KD 1 to KD 1,000 per transfer.";

/// The exact researched sarie fee label: the sender's
/// bank charges, capped by the Saudi Central Bank.
pub const SARIE_FEE_REALITY: &str = "The sender's bank charges the fee, capped by the Saudi Central Bank at SAR 0.50 for a transfer up to SAR 2,500 and SAR 1 above that. The receiver pays nothing.";

/// Aani's limits and enrolment condition.
pub const AANI_LIMIT_NOTE: &str = "Aani's limit is AED 50,000 per transaction; the payer's bank may set less. Both the payer and the beneficiary must be enrolled in Aani.";

/// Fawran's limit position: set by the payer's bank.
pub const FAWRAN_LIMIT_NOTE: &str = "The per-transfer limit is set by the payer's bank: QAR 50,000 at launch, and some banks now allow more.";

/// WAMD's published limits and registration condition.
pub const WAMD_LIMIT_NOTE: &str = "WAMD moves KD 1 to KD 1,000 per transfer, up to KD 3,000 per day and KD 20,000 per month. The recipient must have registered their Kuwaiti mobile number for WAMD in their own bank app.";

/// sarie's instant-transfer ceiling.
pub const SARIE_LIMIT_NOTE: &str = "Instant sarie transfers run up to SAR 20,000 per transaction; above that, the payment is not a sarie instant transfer.";

/// The name-check wording carried on Aani instructions.
pub const AANI_NAME_CHECK_NOTE: &str =
    "The payer is told to check the beneficiary name their app shows before confirming.";

/// The name-check wording carried on Fawran
/// instructions: name verification is mandatory.
pub const FAWRAN_NAME_CHECK_NOTE: &str =
    "The payer must verify the beneficiary name shown in their app before completing the transfer.";

/// The name-check wording carried on sarie
/// instructions.
pub const SARIE_NAME_CHECK_NOTE: &str =
    "The payer's app shows the recipient's name before the sender confirms.";

/// One of the four Gulf alias rails.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GulfRail {
    /// Aani (UAE), alias by merchant tag, mobile, email
    /// or IBAN.
    Aani,
    /// Fawran (Qatar), alias by mobile, alias or IBAN.
    Fawran,
    /// WAMD (Kuwait), mobile number only.
    Wamd,
    /// sarie (Saudi Arabia), alias by proxy or IBAN.
    Sarie,
}

impl GulfRail {
    /// All four rails, in pack order (Aani first).
    pub const ALL: [Self; 4] = [Self::Aani, Self::Fawran, Self::Wamd, Self::Sarie];

    /// Parse a rail from its wire name.
    #[must_use]
    pub fn from_wire(name: &str) -> Option<Self> {
        match name {
            "aani" => Some(Self::Aani),
            "fawran" => Some(Self::Fawran),
            "wamd" => Some(Self::Wamd),
            "sarie" => Some(Self::Sarie),
            _ => None,
        }
    }

    /// The wire name of the rail.
    #[must_use]
    pub fn wire_name(self) -> &'static str {
        match self {
            Self::Aani => "aani",
            Self::Fawran => "fawran",
            Self::Wamd => "wamd",
            Self::Sarie => "sarie",
        }
    }

    /// The display name of the rail.
    #[must_use]
    pub fn display_name(self) -> &'static str {
        match self {
            Self::Aani => "Aani (UAE)",
            Self::Fawran => "Fawran (Qatar)",
            Self::Wamd => "WAMD (Kuwait)",
            Self::Sarie => "sarie (Saudi Arabia)",
        }
    }

    /// The rail's currency code.
    #[must_use]
    pub fn currency(self) -> &'static str {
        match self {
            Self::Aani => "AED",
            Self::Fawran => "QAR",
            Self::Wamd => "KWD",
            Self::Sarie => "SAR",
        }
    }

    /// The rail's exact researched fee label.
    #[must_use]
    pub fn fee_reality(self) -> &'static str {
        match self {
            Self::Aani => AANI_FEE_REALITY,
            Self::Fawran => FAWRAN_FEE_REALITY,
            Self::Wamd => WAMD_FEE_REALITY,
            Self::Sarie => SARIE_FEE_REALITY,
        }
    }

    /// The price status of the rail: Aani is UNPRICED
    /// (shown as UNPRICED, never as free), WAMD is free,
    /// and Fawran and sarie are priced by the sender's
    /// bank tariff.
    #[must_use]
    pub fn price_status(self) -> &'static str {
        match self {
            Self::Aani => "unpriced",
            Self::Fawran => "bank_tariff",
            Self::Wamd => "free",
            Self::Sarie => "bank_tariff",
        }
    }

    /// The rail's limit note.
    #[must_use]
    pub fn limit_note(self) -> &'static str {
        match self {
            Self::Aani => AANI_LIMIT_NOTE,
            Self::Fawran => FAWRAN_LIMIT_NOTE,
            Self::Wamd => WAMD_LIMIT_NOTE,
            Self::Sarie => SARIE_LIMIT_NOTE,
        }
    }

    /// The rail's payer name-check note, where the
    /// scheme's flow has one. WAMD's flow (mobile number,
    /// amount, purpose) shows no name check in the
    /// researched material, so it carries none.
    #[must_use]
    pub fn name_check_note(self) -> Option<&'static str> {
        match self {
            Self::Aani => Some(AANI_NAME_CHECK_NOTE),
            Self::Fawran => Some(FAWRAN_NAME_CHECK_NOTE),
            Self::Wamd => None,
            Self::Sarie => Some(SARIE_NAME_CHECK_NOTE),
        }
    }

    /// Fraction digits of the rail's currency: the
    /// Kuwaiti dinar has three (fils); the others two.
    #[must_use]
    pub fn fraction_digits(self) -> usize {
        match self {
            Self::Wamd => 3,
            _ => 2,
        }
    }

    /// The (length, prefix) shape of the rail's IBAN, or
    /// `None` where the rail has no IBAN form (WAMD is
    /// mobile-only; a Kuwaiti IBAN transfer is an
    /// ordinary bank transfer, not WAMD).
    fn iban_shape(self) -> Option<(usize, &'static str)> {
        match self {
            Self::Aani => Some((23, "AE")),
            Self::Fawran => Some((29, "QA")),
            Self::Wamd => None,
            Self::Sarie => Some((24, "SA")),
        }
    }
}

/// One Gulf payment address, in any of the forms the
/// rails accept. The value is stored exactly as entered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GulfAddress {
    /// Aani merchant tag, issued by the merchant's bank
    /// or PSP on enrolment.
    MerchantTag(String),
    /// A mobile number registered at the bank.
    Mobile(String),
    /// A Fawran custom alias. Alias rules are set by each
    /// bank; no single public table exists, so no rule is
    /// invented here.
    Alias(String),
    /// A Saudi national ID or Iqama number (sarie proxy).
    NationalId(String),
    /// An email address (Aani and sarie proxy).
    Email(String),
    /// A Saudi company unified number (sarie proxy).
    UnifiedNumber(String),
    /// An IBAN of the rail's country.
    Iban(String),
}

impl GulfAddress {
    /// The wire name of the address form.
    #[must_use]
    pub fn form_name(&self) -> &'static str {
        match self {
            Self::MerchantTag(_) => "tag",
            Self::Mobile(_) => "mobile",
            Self::Alias(_) => "alias",
            Self::NationalId(_) => "national_id",
            Self::Email(_) => "email",
            Self::UnifiedNumber(_) => "unified_number",
            Self::Iban(_) => "iban",
        }
    }

    /// The address value, exactly as entered.
    #[must_use]
    pub fn value(&self) -> &str {
        match self {
            Self::MerchantTag(v)
            | Self::Mobile(v)
            | Self::Alias(v)
            | Self::NationalId(v)
            | Self::Email(v)
            | Self::UnifiedNumber(v)
            | Self::Iban(v) => v,
        }
    }

    /// Build an address for one rail from a form name and
    /// a value, applying only the researched rules: the
    /// form must be one the rail actually offers, values
    /// are stored exactly as entered, alias-style forms
    /// carry no invented character or length rule (their
    /// rules are per-bank and unpublished as one table),
    /// an email must have the definitional shape of an
    /// email address, and an IBAN must match the rail's
    /// country shape with the `sepa` crate's check digits.
    ///
    /// # Errors
    /// Returns a clear message for a form the rail does
    /// not offer or a value outside the researched rules.
    pub fn from_form(rail: GulfRail, form: &str, value: &str) -> Result<Self, String> {
        let value = value.trim();
        let mobile = |v: &str| -> Result<Self, String> {
            if v.is_empty() || !v.chars().all(|c| c.is_ascii_digit() || c == '+') {
                return Err("a mobile number is digits, optionally starting with +".to_string());
            }
            Ok(Self::Mobile(v.to_string()))
        };
        let as_entered = |v: &str, what: &str| -> Result<String, String> {
            if v.is_empty() {
                return Err(format!("{what} is required"));
            }
            Ok(v.to_string())
        };
        match (rail, form) {
            (GulfRail::Aani, "tag") => {
                Ok(Self::MerchantTag(as_entered(value, "a merchant tag")?))
            }
            (GulfRail::Fawran, "alias") => Ok(Self::Alias(as_entered(value, "an alias")?)),
            (GulfRail::Sarie, "national_id") => {
                Ok(Self::NationalId(as_entered(value, "a national ID or Iqama number")?))
            }
            (GulfRail::Sarie, "unified_number") => Ok(Self::UnifiedNumber(as_entered(
                value,
                "a company unified number",
            )?)),
            (GulfRail::Aani | GulfRail::Sarie, "email") => {
                let (name, domain) = value
                    .split_once('@')
                    .ok_or_else(|| "an email address contains @".to_string())?;
                if name.is_empty() || domain.is_empty() || value.matches('@').count() != 1 {
                    return Err("an email address is a name, @, and a domain".to_string());
                }
                Ok(Self::Email(value.to_string()))
            }
            (_, "mobile") => mobile(value),
            (_, "iban") => {
                let Some((len, prefix)) = rail.iban_shape() else {
                    return Err(format!(
                        "{} has no IBAN form; it pays a mobile number only",
                        rail.display_name()
                    ));
                };
                if value.len() != len || !value.starts_with(prefix) {
                    return Err(format!(
                        "a {} IBAN is {len} characters starting with {prefix}",
                        rail.display_name()
                    ));
                }
                sepa::validate_iban(value).map_err(|e| format!("IBAN is not valid: {e}"))?;
                Ok(Self::Iban(value.to_string()))
            }
            (_, other) => Err(format!(
                "address form '{other}' is not offered by {} (accepted forms are listed in the rail's info)",
                rail.display_name()
            )),
        }
    }
}

/// Validate an amount text for a rail, mirroring the
/// shared `europe_rails` rules but allowing the rail's
/// own fraction digits (the dinar's three).
///
/// # Errors
/// Returns a message for a malformed or non-positive
/// amount.
pub fn validate_amount_text_for(amount: &str, fraction_digits: usize) -> Result<(), String> {
    let valid = !amount.is_empty()
        && amount.len() <= 12
        && amount.chars().all(|c| c.is_ascii_digit() || c == '.')
        && amount.matches('.').count() <= 1
        && !amount.starts_with('.')
        && !amount.ends_with('.')
        && amount
            .split('.')
            .nth(1)
            .is_none_or(|fraction| fraction.len() <= fraction_digits)
        && amount
            .trim_start_matches('0')
            .trim_start_matches('.')
            .chars()
            .any(|c| c != '0');
    if valid {
        Ok(())
    } else {
        Err(format!(
            "amount '{amount}' must be a positive decimal with at most {fraction_digits} fraction digits"
        ))
    }
}

/// Convert a validated amount text to minor units at
/// the rail's fraction scale (100, or 1000 for KWD).
///
/// # Errors
/// Returns a message for a malformed or overflowing
/// amount.
pub fn amount_text_to_minor_for(amount: &str, fraction_digits: usize) -> Result<u64, String> {
    validate_amount_text_for(amount, fraction_digits)?;
    let scale = 10u64.pow(u32::try_from(fraction_digits).unwrap_or(2));
    let (whole, fraction) = match amount.split_once('.') {
        Some((w, f)) => (w, f),
        None => (amount, ""),
    };
    let whole: u64 = whole
        .parse()
        .map_err(|_| format!("amount '{amount}' is too large"))?;
    let mut fraction_value: u64 = if fraction.is_empty() {
        0
    } else {
        fraction.parse().map_err(|_| "bad fraction")?
    };
    for _ in fraction.len()..fraction_digits {
        fraction_value *= 10;
    }
    whole
        .checked_mul(scale)
        .and_then(|w| w.checked_add(fraction_value))
        .ok_or_else(|| format!("amount '{amount}' is too large"))
}

/// One Gulf payment instruction: everything the payer
/// needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GulfInstruction {
    pub rail: GulfRail,
    pub address: GulfAddress,
    pub beneficiary_name: String,
    pub amount_text: String,
    pub reference: String,
    pub purpose: Option<String>,
}

/// A registered Gulf account: one payment address on one
/// rail and the beneficiary name the bank holds, plus the
/// honest verification state and the bank-terms gate.
/// Registration records an address that already exists;
/// the node issues nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GulfRegistration {
    rail: GulfRail,
    address: GulfAddress,
    beneficiary_name: String,
    scope: RailAccountScope,
    verification: VerificationState,
    bank_terms_on_file: bool,
}

impl GulfRegistration {
    /// Register a Gulf account at operator scope. Starts
    /// `unverified`, always, with the bank merchant
    /// terms NOT on file.
    ///
    /// # Errors
    /// Returns a message for an empty beneficiary name.
    pub fn register(
        rail: GulfRail,
        address: GulfAddress,
        beneficiary_name: &str,
    ) -> Result<Self, String> {
        Self::register_scoped(rail, address, beneficiary_name, RailAccountScope::Operator)
    }

    /// Register a Gulf account at an explicit scope.
    ///
    /// # Errors
    /// Returns a message for an empty beneficiary name.
    pub fn register_scoped(
        rail: GulfRail,
        address: GulfAddress,
        beneficiary_name: &str,
        scope: RailAccountScope,
    ) -> Result<Self, String> {
        let name = beneficiary_name.trim();
        if name.is_empty() {
            return Err("the beneficiary name is required".to_string());
        }
        Ok(Self {
            rail,
            address,
            beneficiary_name: name.to_string(),
            scope,
            verification: VerificationState::Unverified,
            bank_terms_on_file: false,
        })
    }

    /// Record the operator's attestation for this
    /// registration.
    pub fn mark_verified_by_operator(&mut self) {
        self.verification = VerificationState::Verified;
    }

    /// Record that the account holder's bank merchant
    /// terms for this rail are on file. This is the
    /// attestation that switches the rail on for this
    /// account.
    pub fn record_bank_terms_on_file(&mut self) {
        self.bank_terms_on_file = true;
    }

    /// Whether the bank merchant terms are on file for
    /// this account.
    #[must_use]
    pub fn bank_terms_on_file(&self) -> bool {
        self.bank_terms_on_file
    }

    /// The rail this account is on.
    #[must_use]
    pub fn rail(&self) -> GulfRail {
        self.rail
    }

    /// The registered payment address.
    #[must_use]
    pub fn address(&self) -> &GulfAddress {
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

    /// The payment instruction for one invoice. The
    /// invoice reference rides as the reference the payer
    /// quotes back with his claim.
    ///
    /// # Errors
    /// Returns a message when the bank merchant terms
    /// are not on file for this account (the rail is not
    /// switched on for it yet) or for an invalid amount.
    pub fn instruction_for(
        &self,
        invoice_id: &str,
        amount_text: &str,
        purpose: Option<&str>,
    ) -> Result<GulfInstruction, String> {
        if !self.bank_terms_on_file {
            return Err(format!(
                "the bank merchant terms for {} are not on file for this account; the rail is not switched on for it yet",
                self.rail.display_name()
            ));
        }
        validate_amount_text_for(amount_text, self.rail.fraction_digits())?;
        Ok(GulfInstruction {
            rail: self.rail,
            address: self.address.clone(),
            beneficiary_name: self.beneficiary_name.clone(),
            amount_text: amount_text.to_string(),
            reference: invoice_id.to_string(),
            purpose: purpose.map(str::to_string),
        })
    }
}

/// Choose the registration for one payment on one rail:
/// the merchant's own account first, otherwise the
/// operator's. Mirrors the KHQR and EMVCo selection rule.
#[must_use]
pub fn select_registration<'a>(
    registrations: &'a [GulfRegistration],
    rail: GulfRail,
    merchant_id: Option<&str>,
) -> Option<&'a GulfRegistration> {
    if let Some(merchant) = merchant_id {
        let scope = RailAccountScope::Merchant(merchant.to_string());
        if let Some(found) = registrations
            .iter()
            .find(|r| r.rail() == rail && r.scope() == &scope)
        {
            return Some(found);
        }
    }
    registrations
        .iter()
        .find(|r| r.rail() == rail && r.scope() == &RailAccountScope::Operator)
}
