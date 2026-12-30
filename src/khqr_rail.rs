//! KHQR native rail (Cambodia), feature `fiat`, off by
//! default: ONE profile on the shared EMVCo TLV builder in
//! `src/emvco_rails.rs` (`tlv`, `with_crc`, `crc16_ccitt` are
//! reused, never reimplemented).
//!
//! Design source: `sweeproute-rails-build-20261230/research/
//! emvco-khqr-karekod.md` section 1, from the National Bank of
//! Cambodia KHQR Content Guideline v1.4 and SDK Document 2.9.
//! KHQR does not fit the six profiles' shape, in four ways the
//! research proves from the NBC documents:
//!
//! - There is NO globally unique identifier string. Subtag 00
//!   of the merchant template holds the Bakong account ID
//!   itself (`name@bankcode`, max 32 characters).
//! - There are TWO merchant templates: tag 29 for an
//!   individual or solo merchant, tag 30 for a corporate
//!   merchant (whose subtag 01 carries the merchant ID).
//! - Dynamic codes carry the tag 99 timestamp template:
//!   subtag 00 is the creation time in milliseconds since the
//!   Unix epoch, and current SDKs also require subtag 01, the
//!   expiry time, on dynamic codes. The builder takes both as
//!   inputs (it owns no clock); the API layer always sets an
//!   expiry on a dynamic code.
//! - One code carries ONE currency: field 53 is 116 (KHR) or
//!   840 (USD), field 58 is KH, field 52 defaults to 5999.
//!
//! Amount rendering follows the sources exactly: the payload
//! carries the caller's decimal string, validated here. The
//! NBC Guideline's own dynamic example renders 1,000 riel as
//! `1000`; the official SDK renders amounts in float form
//! (`5000.0`). Both are CRC-verified in the golden vectors
//! below, so the builder does not invent a third rendering.
//! [`format_amount_minor`] is the API layer's one rendering:
//! whole riels for KHR, two decimals for USD.
//!
//! Fee reality, exactly as researched: KHQR itself is FREE
//! by NBC rule — no fee is charged by the Bakong system and
//! the full amount reaches the merchant. Bank products built
//! on top of KHQR (for example ABA Pay) carry their own
//! prices; those are product prices, not KHQR prices, and the
//! label says so.
//!
//! Confirmation is the house model, unchanged: `awaiting` →
//! `claimed` (a payer-submitted reference is a claim, never
//! proof) → `confirmed` (the account owner, from his own bank
//! app or statement). The state machine is
//! [`crate::emvco_rails::RailPaymentState`], reused as-is.
//! Registration states are the shared
//! [`crate::sepa_rail::VerificationState`] states.
//!
//! Library verdict (research section 3): `khqr-core` 0.4.3
//! is SPEC-ONLY — pre-1.0, weeks old, a few hundred
//! downloads — so it is a cross-check reference, not a
//! dependency. This profile is hand-built on the shared TLV
//! builder, which is the remainder the research assigns.

use crate::emvco_rails::{tlv, with_crc, EmvcoError};
use crate::sepa_rail::{RailAccountScope, VerificationState};

/// The fee-reality label for KHQR, exactly as researched.
/// Exposed verbatim by the operator API and the dashboard.
pub const KHQR_FEE_REALITY: &str = "KHQR: free. No fee is charged by the Bakong system for a KHQR payment and the full amount reaches the merchant's account. A bank product built on KHQR (for example ABA Pay) can carry its own price; that price belongs to that product, not to KHQR.";

/// Default merchant category code (field 52) when the
/// merchant's real category is not known, per the NBC
/// Guideline examples.
pub const DEFAULT_CATEGORY_CODE: &str = "5999";

/// Which merchant template a KHQR code uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KhqrAccountKind {
    /// Tag 29: individual or solo merchant.
    Individual,
    /// Tag 30: corporate merchant (merchant ID required).
    Corporate,
}

impl KhqrAccountKind {
    /// Stable wire name.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Individual => "individual",
            Self::Corporate => "corporate",
        }
    }

    /// Parse a wire name.
    ///
    /// # Errors
    /// Returns [`KhqrError::InvalidAccountKind`] for any
    /// other value.
    pub fn from_wire(raw: &str) -> Result<Self, KhqrError> {
        match raw {
            "individual" => Ok(Self::Individual),
            "corporate" => Ok(Self::Corporate),
            _ => Err(KhqrError::InvalidAccountKind(raw.to_string())),
        }
    }

    /// The EMVCo template tag for this kind.
    fn template_tag(self) -> &'static str {
        match self {
            Self::Individual => "29",
            Self::Corporate => "30",
        }
    }
}

/// The one currency a KHQR code carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KhqrCurrency {
    /// Cambodian riel (field 53 = 116). Amounts are whole
    /// riels; there is no minor unit.
    Khr,
    /// US dollar (field 53 = 840). Minor unit is cents.
    Usd,
}

impl KhqrCurrency {
    /// Stable wire name (ISO 4217 alphabetic).
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Khr => "KHR",
            Self::Usd => "USD",
        }
    }

    /// Parse a wire name.
    ///
    /// # Errors
    /// Returns [`KhqrError::InvalidCurrency`] for any other
    /// value.
    pub fn from_wire(raw: &str) -> Result<Self, KhqrError> {
        match raw {
            "KHR" => Ok(Self::Khr),
            "USD" => Ok(Self::Usd),
            _ => Err(KhqrError::InvalidCurrency(raw.to_string())),
        }
    }

    /// ISO 4217 numeric code (EMVCo field 53).
    fn numeric(self) -> &'static str {
        match self {
            Self::Khr => "116",
            Self::Usd => "840",
        }
    }
}

/// Why a KHQR operation was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KhqrError {
    /// Account kind wire name not recognised.
    InvalidAccountKind(String),
    /// Currency wire name not recognised.
    InvalidCurrency(String),
    /// Bakong account ID malformed.
    InvalidAccountId(String),
    /// Corporate code without a merchant ID, or an individual
    /// code carrying one.
    MerchantIdMismatch(String),
    /// Category code not exactly four digits.
    InvalidCategoryCode,
    /// Amount text not a positive decimal string.
    InvalidAmount,
    /// Holder or merchant name or city empty or over its
    /// field limit.
    InvalidName,
    /// Timestamp inputs inconsistent (expiry without
    /// creation, or expiry not after creation).
    InvalidTimestamp,
    /// A TLV field value exceeds the two-digit length format.
    FieldTooLong(String),
}

impl std::fmt::Display for KhqrError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidAccountKind(raw) => write!(f, "unknown KHQR account kind: {raw}"),
            Self::InvalidCurrency(raw) => write!(f, "unknown KHQR currency: {raw}"),
            Self::InvalidAccountId(why) => write!(f, "invalid Bakong account id: {why}"),
            Self::MerchantIdMismatch(why) => write!(f, "KHQR merchant id mismatch: {why}"),
            Self::InvalidCategoryCode => {
                write!(f, "KHQR category code must be exactly four digits")
            }
            Self::InvalidAmount => {
                write!(f, "KHQR amount must be a positive decimal string")
            }
            Self::InvalidName => {
                write!(f, "KHQR merchant name or city is empty or over its limit")
            }
            Self::InvalidTimestamp => {
                write!(f, "KHQR expiry needs a creation time and must be after it")
            }
            Self::FieldTooLong(field) => write!(f, "KHQR field too long: {field}"),
        }
    }
}

impl std::error::Error for KhqrError {}

impl From<EmvcoError> for KhqrError {
    fn from(error: EmvcoError) -> Self {
        match error {
            EmvcoError::FieldTooLong(field) => Self::FieldTooLong(field),
            _ => Self::FieldTooLong("template".to_string()),
        }
    }
}

/// Validate a Bakong account ID: `name@bankcode`, at most 32
/// characters, exactly one `@`, no spaces, both sides
/// non-empty (NBC Guideline section 1.3).
fn validate_bakong_id(account_id: &str) -> Result<&str, KhqrError> {
    let account_id = account_id.trim();
    if account_id.is_empty() || account_id.chars().count() > 32 {
        return Err(KhqrError::InvalidAccountId(
            "Bakong account id must be 1 to 32 characters".to_string(),
        ));
    }
    if account_id.contains(char::is_whitespace) {
        return Err(KhqrError::InvalidAccountId(
            "Bakong account id must not contain spaces".to_string(),
        ));
    }
    let mut parts = account_id.split('@');
    let (Some(name), Some(bank), None) = (parts.next(), parts.next(), parts.next()) else {
        return Err(KhqrError::InvalidAccountId(
            "Bakong account id must be in the form name@bankcode".to_string(),
        ));
    };
    if name.is_empty() || bank.is_empty() {
        return Err(KhqrError::InvalidAccountId(
            "Bakong account id needs a name and a bank code around the @".to_string(),
        ));
    }
    Ok(account_id)
}

/// Validate an amount string: digits with an optional single
/// decimal point and one or two decimal places, and a value
/// above zero. The string itself is what the payload carries
/// (see the module docs on amount rendering).
fn validate_amount_text(text: &str) -> Result<(), KhqrError> {
    let text = text.trim();
    let (whole, frac) = match text.split_once('.') {
        Some((whole, frac)) => (whole, Some(frac)),
        None => (text, None),
    };
    if whole.is_empty() || !whole.bytes().all(|b| b.is_ascii_digit()) {
        return Err(KhqrError::InvalidAmount);
    }
    if let Some(frac) = frac {
        if frac.is_empty() || frac.len() > 2 || !frac.bytes().all(|b| b.is_ascii_digit()) {
            return Err(KhqrError::InvalidAmount);
        }
    }
    if !text.bytes().any(|b| b.is_ascii_digit() && b != b'0') {
        return Err(KhqrError::InvalidAmount);
    }
    Ok(())
}

/// The API layer's one amount rendering from minor units:
/// whole riels for KHR (there is no minor unit), two
/// decimals for USD cents.
///
/// # Errors
/// Returns [`KhqrError::InvalidAmount`] for a non-positive
/// amount.
pub fn format_amount_minor(currency: KhqrCurrency, amount_minor: i64) -> Result<String, KhqrError> {
    if amount_minor <= 0 {
        return Err(KhqrError::InvalidAmount);
    }
    match currency {
        KhqrCurrency::Khr => Ok(amount_minor.to_string()),
        KhqrCurrency::Usd => Ok(format!("{}.{:02}", amount_minor / 100, amount_minor % 100)),
    }
}

/// Inputs for one KHQR payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KhqrPayment {
    /// Bakong account ID (`name@bankcode`).
    pub account_id: String,
    /// Individual (tag 29) or corporate (tag 30).
    pub kind: KhqrAccountKind,
    /// Merchant ID (tag 30 subtag 01). Required for a
    /// corporate code, refused for an individual code.
    pub merchant_id: Option<String>,
    /// Acquiring bank name (subtag 02 of either template).
    pub acquiring_bank: Option<String>,
    /// The one currency this code carries.
    pub currency: KhqrCurrency,
    /// Merchant category code (field 52); pass
    /// [`DEFAULT_CATEGORY_CODE`] when the real one is not
    /// known.
    pub category_code: String,
    /// Merchant name as the payer sees it (max 25 chars).
    pub merchant_name: String,
    /// Merchant city (max 15 chars).
    pub merchant_city: String,
    /// Exact amount as a decimal string; `None` builds a
    /// static code. See the module docs on rendering.
    pub amount_text: Option<String>,
    /// Field 62 subtag 01: bill number (the invoice
    /// reference on invoice codes).
    pub bill_number: Option<String>,
    /// Field 62 subtag 02: mobile number.
    pub mobile: Option<String>,
    /// Field 62 subtag 03: store label.
    pub store_label: Option<String>,
    /// Field 62 subtag 07: terminal label.
    pub terminal_label: Option<String>,
    /// Field 62 subtag 08: purpose of transaction.
    pub purpose: Option<String>,
    /// Tag 99 subtag 00: creation time, milliseconds since
    /// the Unix epoch.
    pub created_ms: Option<i64>,
    /// Tag 99 subtag 01: expiry time, milliseconds since
    /// the Unix epoch. Current SDKs require it on dynamic
    /// codes; the API layer always sets it there.
    pub expires_ms: Option<i64>,
}

/// The merchant-account-information template (tag 29 or 30).
/// Subtag 00 is the Bakong account ID itself — there is no
/// GUI string in KHQR.
fn merchant_template(payment: &KhqrPayment) -> Result<String, KhqrError> {
    let account = validate_bakong_id(&payment.account_id)?;
    let mut inner = tlv("00", account)?;
    match payment.kind {
        KhqrAccountKind::Corporate => {
            let merchant_id = payment
                .merchant_id
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .ok_or_else(|| {
                    KhqrError::MerchantIdMismatch(
                        "a corporate KHQR code needs the merchant id from the acquiring bank"
                            .to_string(),
                    )
                })?;
            inner.push_str(&tlv("01", merchant_id)?);
        }
        KhqrAccountKind::Individual => {
            if payment
                .merchant_id
                .as_deref()
                .map(str::trim)
                .is_some_and(|value| !value.is_empty())
            {
                return Err(KhqrError::MerchantIdMismatch(
                    "an individual KHQR code carries no merchant id (tag 29 subtag 01 is remittance-only)"
                        .to_string(),
                ));
            }
        }
    }
    if let Some(bank) = payment
        .acquiring_bank
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        inner.push_str(&tlv("02", bank)?);
    }
    Ok(tlv(payment.kind.template_tag(), &inner)?)
}

/// Field 62, emitted only when at least one subtag is set,
/// in subtag order 01, 02, 03, 07, 08.
fn additional_data(payment: &KhqrPayment) -> Result<Option<String>, KhqrError> {
    let fields: [(&str, &Option<String>); 5] = [
        ("01", &payment.bill_number),
        ("02", &payment.mobile),
        ("03", &payment.store_label),
        ("07", &payment.terminal_label),
        ("08", &payment.purpose),
    ];
    let mut inner = String::new();
    for (subtag, value) in fields {
        if let Some(value) = value.as_deref().map(str::trim).filter(|v| !v.is_empty()) {
            inner.push_str(&tlv(subtag, value)?);
        }
    }
    if inner.is_empty() {
        Ok(None)
    } else {
        Ok(Some(tlv("62", &inner)?))
    }
}

/// Build a complete KHQR payload (with CRC) for one
/// payment. Field order follows the NBC Guideline examples:
/// 00, 01, merchant template, 52, 53, 54, 58, 59, 60, 62,
/// 99, 63.
///
/// # Errors
/// Returns [`KhqrError`] for a bad account ID, merchant ID
/// mismatch, category code, amount, name, city or timestamp
/// pair.
pub fn build_khqr_payload(payment: &KhqrPayment) -> Result<String, KhqrError> {
    let name = payment.merchant_name.trim();
    if name.is_empty() || name.chars().count() > 25 {
        return Err(KhqrError::InvalidName);
    }
    let city = payment.merchant_city.trim();
    if city.is_empty() || city.chars().count() > 15 {
        return Err(KhqrError::InvalidName);
    }
    let category = payment.category_code.trim();
    if category.len() != 4 || !category.bytes().all(|b| b.is_ascii_digit()) {
        return Err(KhqrError::InvalidCategoryCode);
    }
    if let Some(amount) = &payment.amount_text {
        validate_amount_text(amount)?;
    }
    match (payment.created_ms, payment.expires_ms) {
        (None, Some(_)) => return Err(KhqrError::InvalidTimestamp),
        (Some(created), Some(expires)) if expires <= created => {
            return Err(KhqrError::InvalidTimestamp);
        }
        _ => {}
    }
    let mut body = String::new();
    body.push_str(&tlv("00", "01")?);
    body.push_str(&tlv(
        "01",
        if payment.amount_text.is_some() {
            "12"
        } else {
            "11"
        },
    )?);
    body.push_str(&merchant_template(payment)?);
    body.push_str(&tlv("52", category)?);
    body.push_str(&tlv("53", payment.currency.numeric())?);
    if let Some(amount) = &payment.amount_text {
        body.push_str(&tlv("54", amount.trim())?);
    }
    body.push_str(&tlv("58", "KH")?);
    body.push_str(&tlv("59", name)?);
    body.push_str(&tlv("60", city)?);
    if let Some(additional) = additional_data(payment)? {
        body.push_str(&additional);
    }
    if let Some(created) = payment.created_ms {
        let mut inner = tlv("00", &created.to_string())?;
        if let Some(expires) = payment.expires_ms {
            inner.push_str(&tlv("01", &expires.to_string())?);
        }
        body.push_str(&tlv("99", &inner)?);
    }
    Ok(with_crc(&body))
}

/// A registration on the KHQR rail: the Bakong identity a
/// merchant or operator already holds at a Bakong member
/// institution, plus the honest verification state. The node
/// cannot issue a Bakong account ID; registration here
/// records one that already exists (research section 1.7).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KhqrRegistration {
    account_id: String,
    kind: KhqrAccountKind,
    merchant_id: Option<String>,
    acquiring_bank: Option<String>,
    currency: KhqrCurrency,
    scope: RailAccountScope,
    verification: VerificationState,
}

impl KhqrRegistration {
    /// Register a Bakong identity at operator scope. Starts
    /// `unverified`, always.
    ///
    /// # Errors
    /// Returns [`KhqrError`] for a bad account ID or a
    /// merchant ID mismatch for the account kind.
    pub fn register(
        account_id: &str,
        kind: KhqrAccountKind,
        merchant_id: Option<&str>,
        acquiring_bank: Option<&str>,
        currency: KhqrCurrency,
    ) -> Result<Self, KhqrError> {
        Self::register_scoped(
            account_id,
            kind,
            merchant_id,
            acquiring_bank,
            currency,
            RailAccountScope::Operator,
        )
    }

    /// Register a Bakong identity at an explicit scope: the
    /// operator's own, or one merchant's own (merchant scope
    /// pays the merchant's bank account directly).
    ///
    /// # Errors
    /// Returns [`KhqrError`] for a bad account ID or a
    /// merchant ID mismatch for the account kind.
    pub fn register_scoped(
        account_id: &str,
        kind: KhqrAccountKind,
        merchant_id: Option<&str>,
        acquiring_bank: Option<&str>,
        currency: KhqrCurrency,
        scope: RailAccountScope,
    ) -> Result<Self, KhqrError> {
        let account_id = validate_bakong_id(account_id)?.to_string();
        let merchant_id = merchant_id
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string);
        match (kind, &merchant_id) {
            (KhqrAccountKind::Corporate, None) => {
                return Err(KhqrError::MerchantIdMismatch(
                    "a corporate KHQR registration needs the merchant id from the acquiring bank"
                        .to_string(),
                ));
            }
            (KhqrAccountKind::Individual, Some(_)) => {
                return Err(KhqrError::MerchantIdMismatch(
                    "an individual KHQR registration carries no merchant id".to_string(),
                ));
            }
            _ => {}
        }
        Ok(Self {
            account_id,
            kind,
            merchant_id,
            acquiring_bank: acquiring_bank
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_string),
            currency,
            scope,
            verification: VerificationState::Unverified,
        })
    }

    /// Record the operator's attestation for this
    /// registration.
    pub fn mark_verified_by_operator(&mut self) {
        self.verification = VerificationState::Verified;
    }

    /// The registered Bakong account ID.
    #[must_use]
    pub fn account_id(&self) -> &str {
        &self.account_id
    }

    /// Individual or corporate.
    #[must_use]
    pub fn kind(&self) -> KhqrAccountKind {
        self.kind
    }

    /// The acquiring-bank merchant ID, for corporate codes.
    #[must_use]
    pub fn merchant_id(&self) -> Option<&str> {
        self.merchant_id.as_deref()
    }

    /// The acquiring bank name, when recorded.
    #[must_use]
    pub fn acquiring_bank(&self) -> Option<&str> {
        self.acquiring_bank.as_deref()
    }

    /// The one currency this registration's codes carry.
    #[must_use]
    pub fn currency(&self) -> KhqrCurrency {
        self.currency
    }

    /// The scope this registration belongs to.
    #[must_use]
    pub fn scope(&self) -> &RailAccountScope {
        &self.scope
    }

    /// The honest verification state.
    #[must_use]
    pub fn verification(&self) -> VerificationState {
        self.verification
    }

    /// Build the payment inputs for one invoice from this
    /// registration: the registered identity, kind, merchant
    /// ID, bank and currency, with the caller's name, city,
    /// amount text and invoice reference filled in.
    #[must_use]
    pub fn payment_for(
        &self,
        merchant_name: &str,
        merchant_city: &str,
        amount_text: Option<String>,
        bill_number: Option<String>,
    ) -> KhqrPayment {
        KhqrPayment {
            account_id: self.account_id.clone(),
            kind: self.kind,
            merchant_id: self.merchant_id.clone(),
            acquiring_bank: self.acquiring_bank.clone(),
            currency: self.currency,
            category_code: DEFAULT_CATEGORY_CODE.to_string(),
            merchant_name: merchant_name.to_string(),
            merchant_city: merchant_city.to_string(),
            amount_text,
            bill_number,
            mobile: None,
            store_label: None,
            terminal_label: None,
            purpose: None,
            created_ms: None,
            expires_ms: None,
        }
    }
}

/// Choose the registration an invoice pays: the merchant's
/// own registration when he has one, otherwise the
/// operator's. Mirrors
/// [`crate::emvco_rails::select_registration`].
#[must_use]
pub fn select_registration<'a>(
    registrations: &'a [KhqrRegistration],
    merchant_id: Option<&str>,
) -> Option<&'a KhqrRegistration> {
    if let Some(merchant_id) = merchant_id {
        let merchant_scope = RailAccountScope::Merchant(merchant_id.to_string());
        if let Some(found) = registrations.iter().find(|r| r.scope() == &merchant_scope) {
            return Some(found);
        }
    }
    registrations
        .iter()
        .find(|r| r.scope() == &RailAccountScope::Operator)
}

#[cfg(test)]
mod tests;
