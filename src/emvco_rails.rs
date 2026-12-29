//! EMVCo native rails (feature `fiat`, off by default): ONE
//! shared EMVCo merchant-presented TLV payload module covering
//! PromptPay, VietQR, PayNow/SGQR, DuitNow QR, QR Ph and QRIS.
//!
//! Design source: `sweeproute-native-rails-20261229/REPORT.md`
//! sections 4.1–4.6. Every payload is the same EMVCo TLV format
//! (two-digit id, two-digit length, value) closed by the
//! CRC16-CCITT checksum in field 63. What differs per rail is
//! only the merchant-account-information template (its globally
//! unique identifier and subtags), the currency and country
//! codes, and — critically — the fee reality, which is NOT the
//! same per rail and is never blurred:
//!
//! - QRIS, DuitNow QR and QR Ph are NOT free. Their labels say
//!   so, with the regulated or acquirer rates from the report.
//! - No rail in this module is labelled "free" unless the
//!   report says so, and then only with the report's conditions
//!   attached (for example the PayNow waiver end date).
//!
//! Confirmation states are identical to the UPI packet:
//! `awaiting` → `claimed` (the payer submitted a reference —
//! a claim, never proof) → `confirmed` (the operator confirmed
//! from his own bank app or statement). There is deliberately
//! no automatic confirmation on these rails: no statement
//! matcher exists for them, so nothing here auto-confirms.
//! Confirmation source labels are exact strings, exposed by
//! the operator API.
//!
//! Registration follows the same honest verification states as
//! UPI and SEPA (`unverified` → operator-attested `verified`).
//! Where a scheme needs an acquirer-issued merchant ID
//! (DuitNow QR, QR Ph, QRIS), the node can only build a payload
//! for an ID the operator already holds; it cannot issue one,
//! and the acquirer's fee applies whatever payload we build.

use crate::sepa_rail::VerificationState;

/// Exact label for the payer-reference step. A submitted
/// reference is a claim that can be checked later; it is not
/// proof of payment and never confirms an invoice.
pub const CONFIRMATION_SOURCE_PAYER_CLAIM: &str = "payer-submitted reference (claim, not proof)";

/// Exact label for the only confirmation on these rails: the
/// operator confirming from his own bank app or statement,
/// never from anything the payer shows him.
pub const CONFIRMATION_SOURCE_OPERATOR: &str = "operator confirmation (operator's own bank app)";

/// The six EMVCo rails this module covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmvcoRail {
    /// Thailand — PromptPay / Thai QR.
    PromptPay,
    /// Vietnam — VietQR (NAPAS 247).
    VietQr,
    /// Singapore — PayNow inside SGQR.
    PayNow,
    /// Malaysia — DuitNow QR (acquirer-issued merchant ID).
    DuitNow,
    /// Philippines — QR Ph (provider-issued merchant ID).
    QrPh,
    /// Indonesia — QRIS (acquirer-issued NMID).
    Qris,
}

impl EmvcoRail {
    /// Stable wire name.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::PromptPay => "promptpay",
            Self::VietQr => "vietqr",
            Self::PayNow => "paynow",
            Self::DuitNow => "duitnow",
            Self::QrPh => "qrph",
            Self::Qris => "qris",
        }
    }

    /// Parse a rail wire name.
    ///
    /// # Errors
    /// Returns [`EmvcoError::UnknownRail`] for any other value.
    pub fn from_wire(raw: &str) -> Result<Self, EmvcoError> {
        match raw {
            "promptpay" => Ok(Self::PromptPay),
            "vietqr" => Ok(Self::VietQr),
            "paynow" => Ok(Self::PayNow),
            "duitnow" => Ok(Self::DuitNow),
            "qrph" => Ok(Self::QrPh),
            "qris" => Ok(Self::Qris),
            _ => Err(EmvcoError::UnknownRail(raw.to_string())),
        }
    }

    /// All six rails, for API listings.
    #[must_use]
    pub fn all() -> [Self; 6] {
        [
            Self::PromptPay,
            Self::VietQr,
            Self::PayNow,
            Self::DuitNow,
            Self::QrPh,
            Self::Qris,
        ]
    }

    /// ISO 4217 numeric currency code (EMVCo field 53).
    #[must_use]
    fn currency_numeric(self) -> &'static str {
        match self {
            Self::PromptPay => "764",
            Self::VietQr => "704",
            Self::PayNow => "702",
            Self::DuitNow => "458",
            Self::QrPh => "608",
            Self::Qris => "360",
        }
    }

    /// ISO country code (EMVCo field 58).
    #[must_use]
    fn country(self) -> &'static str {
        match self {
            Self::PromptPay => "TH",
            Self::VietQr => "VN",
            Self::PayNow => "SG",
            Self::DuitNow => "MY",
            Self::QrPh => "PH",
            Self::Qris => "ID",
        }
    }

    /// The fee-reality label for this rail, exactly as the
    /// rails report states it. The operator API exposes these
    /// verbatim. QRIS, DuitNow QR and QR Ph are not free, and
    /// these strings say so; no string here calls a rail free
    /// without the report's own conditions.
    #[must_use]
    pub fn fee_reality(self) -> &'static str {
        match self {
            Self::PromptPay => "PromptPay: free for individual merchants at the four big Thai banks; registered companies pay small charges at some banks (0.35% or THB 5 per transaction at Kasikornbank and Bangkok Bank, THB 1.5 per transaction at SCB). Gateways charge 1.35%-1.65% for the same payment; this native payload avoids the gateway, not every bank charge.",
            Self::VietQr => "VietQR: no scheme MDR is published for plain VietQR and major banks (for example Vietcombank since 2022) make transfers free, so a plain transfer code into the operator's own account is generally free to receive; the exact position is the operator's bank tariff. The separate VietQRPay merchant product may carry a contract fee.",
            Self::PayNow => "PayNow (SGQR): receiving into a business bank account at DBS, OCBC and UOB is waived to zero until 31 December 2028 (the underlying listed fee is S$0.20 per receipt); bank collection apps charge about 0.25% for extras and gateways 0.65% and up. The waiver end date is part of this label, not a footnote.",
            Self::DuitNow => "DuitNow QR: NOT free in general. The merchant ID is issued by the operator's acquirer and that acquirer's MDR applies: micro and small merchants are waived at major acquirers, above that RHB charges 0.35% on account- and e-wallet-funded payments and 0.60% on credit-card-funded payments from 26 October 2026, and some wallets charge up to 1.0%. Generating our own payload does not remove an acquirer MDR.",
            Self::QrPh => "QR Ph: NOT free. The customer pays nothing and the merchant bears the fee, with no legal cap; published gateway pricing is 1.34%. The merchant ID is issued by the operator's bank or provider, whose rate is the real number.",
            Self::Qris => "QRIS: NOT free in general. Bank Indonesia regulated MDR: 0% on transactions up to Rp100,000 for all merchants, micro merchants 0% up to Rp500,000 and 0.3% above, small, medium and large merchants 0.7% above Rp100,000, education 0.6% and fuel stations 0.4% above the band. The merchant ID (NMID) is issued by an acquirer.",
        }
    }
}

/// Why an EMVCo operation was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EmvcoError {
    /// Rail wire name not recognised.
    UnknownRail(String),
    /// Account or merchant identifier malformed for the rail.
    InvalidAccountId(String),
    /// Amount was not positive minor units.
    InvalidAmount,
    /// A TLV field value exceeds the two-digit length format.
    FieldTooLong(&'static str),
    /// Payload could not be parsed as EMVCo TLV.
    MalformedPayload(String),
    /// State transition not allowed from the current state.
    InvalidTransition(String),
    /// Holder or merchant name empty or over the field limit.
    InvalidName,
}

impl std::fmt::Display for EmvcoError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnknownRail(raw) => write!(f, "unknown EMVCo rail: {raw}"),
            Self::InvalidAccountId(why) => write!(f, "invalid rail account id: {why}"),
            Self::InvalidAmount => write!(f, "amount must be positive minor units"),
            Self::FieldTooLong(field) => write!(f, "EMVCo field too long: {field}"),
            Self::MalformedPayload(why) => write!(f, "malformed EMVCo payload: {why}"),
            Self::InvalidTransition(why) => write!(f, "invalid confirmation transition: {why}"),
            Self::InvalidName => write!(f, "merchant name must be 1 to 25 characters"),
        }
    }
}

impl std::error::Error for EmvcoError {}

/// One TLV field: two-digit id, two-digit length, value.
fn tlv(id: &str, value: &str) -> Result<String, EmvcoError> {
    if value.len() > 99 {
        return Err(EmvcoError::FieldTooLong(id));
    }
    Ok(format!("{id}{:02}{value}", value.len()))
}

/// CRC16-CCITT (polynomial 0x1021, initial value 0xFFFF), the
/// EMVCo checksum. This is a checksum, not a hash: it detects
/// transcription errors and signs nothing.
#[must_use]
pub fn crc16_ccitt(data: &[u8]) -> u16 {
    let mut crc: u16 = 0xFFFF;
    for &byte in data {
        crc ^= u16::from(byte) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 {
                (crc << 1) ^ 0x1021
            } else {
                crc << 1
            };
        }
    }
    crc
}

/// Close a payload body with field 63 (the CRC over the body
/// plus the literal `6304`).
fn with_crc(body: &str) -> String {
    let seed = format!("{body}6304");
    format!("{seed}{:04X}", crc16_ccitt(seed.as_bytes()))
}

/// The merchant-account-information template for one rail.
/// `account` is the rail-specific identifier the operator
/// registered; `bank_bin` is used only by VietQR.
fn merchant_account_info(
    rail: EmvcoRail,
    account: &str,
    bank_bin: Option<&str>,
) -> Result<String, EmvcoError> {
    let account = account.trim();
    if account.is_empty() {
        return Err(EmvcoError::InvalidAccountId(
            "identifier must not be empty".to_string(),
        ));
    }
    let (template_id, inner) = match rail {
        EmvcoRail::PromptPay => {
            // Subtag by proxy shape: 0066-prefixed mobile (01),
            // 13-digit national/tax id (02), 15-digit e-wallet (03).
            let subtag = if account.starts_with("0066") && account.len() == 13 {
                "01"
            } else if account.len() == 13 && account.bytes().all(|b| b.is_ascii_digit()) {
                "02"
            } else if account.len() == 15 && account.bytes().all(|b| b.is_ascii_digit()) {
                "03"
            } else {
                return Err(EmvcoError::InvalidAccountId(
                    "PromptPay proxy must be a 0066 mobile, 13-digit id or 15-digit e-wallet id"
                        .to_string(),
                ));
            };
            (
                "29",
                format!(
                    "{}{}",
                    tlv("00", "A000000677010111")?,
                    tlv(subtag, account)?
                ),
            )
        }
        EmvcoRail::VietQr => {
            let bin = bank_bin.unwrap_or_default();
            if bin.len() != 6 || !bin.bytes().all(|b| b.is_ascii_digit()) {
                return Err(EmvcoError::InvalidAccountId(
                    "VietQR needs the 6-digit bank BIN".to_string(),
                ));
            }
            let beneficiary = format!("{}{}", tlv("00", bin)?, tlv("01", account)?);
            (
                "38",
                format!(
                    "{}{}{}",
                    tlv("00", "A000000727")?,
                    tlv("01", &beneficiary)?,
                    tlv("02", "QRIBFTTA")?
                ),
            )
        }
        EmvcoRail::PayNow => (
            "26",
            format!(
                "{}{}{}{}",
                tlv("00", "SG.PAYNOW")?,
                tlv("01", "2")?,
                tlv("02", account)?,
                tlv("03", "0")?
            ),
        ),
        EmvcoRail::DuitNow => (
            "26",
            format!(
                "{}{}",
                tlv("00", "com.paynet.my.duinow")?,
                tlv("01", account)?
            ),
        ),
        EmvcoRail::QrPh => (
            "26",
            format!("{}{}", tlv("00", "com.pmi.p2m")?, tlv("01", account)?),
        ),
        EmvcoRail::Qris => (
            "26",
            format!(
                "{}{}{}{}",
                tlv("00", "ID.CO.QRIS.WWW")?,
                tlv("01", account)?,
                tlv("02", account)?,
                tlv("03", "UMI")?
            ),
        ),
    };
    tlv(template_id, &inner)
}

/// Format minor units as an EMVCo amount string. VietQR amounts
/// are whole dong (no minor unit); the other rails here use two
/// decimals. The caller passes minor units consistently.
fn amount_string(rail: EmvcoRail, amount_minor: i64) -> Result<String, EmvcoError> {
    if amount_minor <= 0 {
        return Err(EmvcoError::InvalidAmount);
    }
    if rail == EmvcoRail::VietQr {
        return Ok(amount_minor.to_string());
    }
    Ok(format!("{}.{:02}", amount_minor / 100, amount_minor % 100))
}

/// Inputs for one EMVCo payment payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmvcoPayment {
    /// Which rail.
    pub rail: EmvcoRail,
    /// The operator's rail identifier (proxy, UEN, merchant ID).
    pub account_id: String,
    /// VietQR only: the 6-digit bank BIN.
    pub bank_bin: Option<String>,
    /// Merchant name as the payer should see it (max 25 chars).
    pub merchant_name: String,
    /// Merchant city (max 15 chars); defaults per call site.
    pub merchant_city: String,
    /// Exact amount in minor units; `None` builds a static code.
    pub amount_minor: Option<i64>,
    /// Unique payment reference for the invoice (field 62/01).
    pub reference: String,
}

/// Build a complete EMVCo payload (with CRC) for one payment.
///
/// # Errors
/// Returns [`EmvcoError`] for a bad identifier, amount or name.
pub fn build_payload(payment: &EmvcoPayment) -> Result<String, EmvcoError> {
    let name = payment.merchant_name.trim();
    if name.is_empty() || name.chars().count() > 25 {
        return Err(EmvcoError::InvalidName);
    }
    let city = payment.merchant_city.trim();
    if city.is_empty() || city.chars().count() > 15 {
        return Err(EmvcoError::InvalidName);
    }
    if payment.reference.trim().is_empty() || payment.reference.len() > 25 {
        return Err(EmvcoError::FieldTooLong("62/01"));
    }
    let mut body = String::new();
    body.push_str(&tlv("00", "01")?);
    body.push_str(&tlv(
        "01",
        if payment.amount_minor.is_some() {
            "12"
        } else {
            "11"
        },
    )?);
    body.push_str(&merchant_account_info(
        payment.rail,
        &payment.account_id,
        payment.bank_bin.as_deref(),
    )?);
    body.push_str(&tlv("53", payment.rail.currency_numeric())?);
    if let Some(amount) = payment.amount_minor {
        body.push_str(&tlv("54", &amount_string(payment.rail, amount)?)?);
    }
    body.push_str(&tlv("58", payment.rail.country())?);
    body.push_str(&tlv("59", name)?);
    body.push_str(&tlv("60", city)?);
    let additional = tlv("01", payment.reference.trim())?;
    body.push_str(&tlv("62", &additional)?);
    Ok(with_crc(&body))
}

/// Parse a payload into (id, value) fields, verifying length
/// framing. Used by the QRIS static-to-dynamic conversion.
fn parse_fields(payload: &str) -> Result<Vec<(String, String)>, EmvcoError> {
    let bytes = payload.as_bytes();
    let mut fields = Vec::new();
    let mut offset = 0;
    while offset < bytes.len() {
        if offset + 4 > bytes.len() {
            return Err(EmvcoError::MalformedPayload(
                "truncated field header".to_string(),
            ));
        }
        let id = &payload[offset..offset + 2];
        let len: usize = payload[offset + 2..offset + 4]
            .parse()
            .map_err(|_| EmvcoError::MalformedPayload("bad field length".to_string()))?;
        let end = offset + 4 + len;
        if end > bytes.len() {
            return Err(EmvcoError::MalformedPayload(
                "field overruns payload".to_string(),
            ));
        }
        fields.push((id.to_string(), payload[offset + 4..end].to_string()));
        offset = end;
    }
    Ok(fields)
}

/// Whether a payload's field 63 CRC is correct.
#[must_use]
pub fn verify_crc(payload: &str) -> bool {
    if payload.len() < 8 {
        return false;
    }
    let (seed, given) = payload.split_at(payload.len() - 4);
    format!("{:04X}", crc16_ccitt(seed.as_bytes())).eq_ignore_ascii_case(given)
}

/// Convert a static QRIS code to a dynamic one: set the point
/// of initiation to dynamic, set the exact amount and the
/// invoice reference, and recompute the CRC. This is the small
/// payload edit the rails report describes; the merchant ID
/// inside the code is the acquirer-issued one and is untouched.
///
/// # Errors
/// Returns [`EmvcoError`] for a malformed payload, a payload
/// that is not QRIS, or a bad amount.
pub fn qris_static_to_dynamic(
    static_payload: &str,
    amount_minor: i64,
    reference: &str,
) -> Result<String, EmvcoError> {
    if !verify_crc(static_payload) {
        return Err(EmvcoError::MalformedPayload(
            "CRC check failed on the static code".to_string(),
        ));
    }
    let fields = parse_fields(static_payload)?;
    let is_qris = fields
        .iter()
        .any(|(id, value)| (id == "26" || id == "51") && value.contains("ID.CO.QRIS.WWW"));
    if !is_qris {
        return Err(EmvcoError::MalformedPayload(
            "payload carries no QRIS merchant account info".to_string(),
        ));
    }
    let amount = amount_string(EmvcoRail::Qris, amount_minor)?;
    let mut body = String::new();
    let mut wrote_amount = false;
    let mut wrote_additional = false;
    for (id, value) in &fields {
        match id.as_str() {
            "63" => {}
            "01" => body.push_str(&tlv("01", "12")?),
            "54" => {
                body.push_str(&tlv("54", &amount)?);
                wrote_amount = true;
            }
            "62" => {
                body.push_str(&tlv("62", &tlv("01", reference)?)?);
                wrote_additional = true;
            }
            _ => body.push_str(&tlv(id, value)?),
        }
    }
    if !wrote_amount {
        // Insert before 58 (country) is not required by the
        // format readers use; appending before the CRC is the
        // conversion the reference tools perform.
        body.push_str(&tlv("54", &amount)?);
    }
    if !wrote_additional {
        body.push_str(&tlv("62", &tlv("01", reference)?)?);
    }
    Ok(with_crc(&body))
}

/// An operator's registration on one EMVCo rail: the rail
/// identifier plus the honest verification state. For
/// acquirer-ID rails this records an ID the operator already
/// holds; registration here issues nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmvcoRegistration {
    rail: EmvcoRail,
    account_id: String,
    verification: VerificationState,
}

impl EmvcoRegistration {
    /// Register an identifier. Starts `unverified`, always.
    ///
    /// # Errors
    /// Returns [`EmvcoError`] for an empty identifier.
    pub fn register(rail: EmvcoRail, account_id: &str) -> Result<Self, EmvcoError> {
        if account_id.trim().is_empty() {
            return Err(EmvcoError::InvalidAccountId(
                "identifier must not be empty".to_string(),
            ));
        }
        Ok(Self {
            rail,
            account_id: account_id.trim().to_string(),
            verification: VerificationState::Unverified,
        })
    }

    /// Record the operator's attestation for this registration.
    pub fn mark_verified_by_operator(&mut self) {
        self.verification = VerificationState::Verified;
    }

    /// The rail.
    #[must_use]
    pub fn rail(&self) -> EmvcoRail {
        self.rail
    }

    /// The registered identifier.
    #[must_use]
    pub fn account_id(&self) -> &str {
        &self.account_id
    }

    /// The honest verification state.
    #[must_use]
    pub fn verification(&self) -> VerificationState {
        self.verification
    }
}

/// Confirmation state of one EMVCo rail payment. Identical to
/// the UPI packet: a payer reference is a claim, and only the
/// operator confirms.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RailPaymentState {
    /// Payload shown; nothing submitted or confirmed.
    Awaiting,
    /// The payer submitted a reference. This is a claim, not
    /// proof; the invoice is not paid in this state.
    Claimed {
        /// The reference the payer submitted.
        payer_reference: String,
    },
    /// The operator confirmed from his own bank app or
    /// statement. The only confirmed state on these rails.
    Confirmed {
        /// The payer reference on record, when one was claimed.
        payer_reference: Option<String>,
        /// Always [`CONFIRMATION_SOURCE_OPERATOR`].
        confirmation_source: &'static str,
    },
}

impl RailPaymentState {
    /// Stable wire name of the state.
    #[must_use]
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Awaiting => "awaiting",
            Self::Claimed { .. } => "claimed",
            Self::Confirmed { .. } => "confirmed",
        }
    }

    /// The confirmation source label, when the state carries
    /// one: the claim label for `Claimed`, the operator label
    /// for `Confirmed`, none for `Awaiting`.
    #[must_use]
    pub fn source_label(&self) -> Option<&'static str> {
        match self {
            Self::Awaiting => None,
            Self::Claimed { .. } => Some(CONFIRMATION_SOURCE_PAYER_CLAIM),
            Self::Confirmed { .. } => Some(CONFIRMATION_SOURCE_OPERATOR),
        }
    }

    /// Record a payer-submitted reference. Moves `Awaiting` to
    /// `Claimed`; never confirms anything.
    ///
    /// # Errors
    /// Returns [`EmvcoError::InvalidTransition`] from any other
    /// state, or for an empty reference.
    pub fn submit_payer_reference(&mut self, reference: &str) -> Result<(), EmvcoError> {
        if reference.trim().is_empty() {
            return Err(EmvcoError::InvalidTransition(
                "payer reference must not be empty".to_string(),
            ));
        }
        match self {
            Self::Awaiting => {
                *self = Self::Claimed {
                    payer_reference: reference.trim().to_string(),
                };
                Ok(())
            }
            _ => Err(EmvcoError::InvalidTransition(format!(
                "cannot submit a payer reference from state {}",
                self.as_str()
            ))),
        }
    }

    /// Confirm as the operator, from the operator's own bank
    /// app or statement. Allowed from `Awaiting` (operator saw
    /// the credit directly) and from `Claimed`.
    ///
    /// # Errors
    /// Returns [`EmvcoError::InvalidTransition`] when already
    /// confirmed.
    pub fn confirm_by_operator(&mut self) -> Result<(), EmvcoError> {
        match self {
            Self::Awaiting => {
                *self = Self::Confirmed {
                    payer_reference: None,
                    confirmation_source: CONFIRMATION_SOURCE_OPERATOR,
                };
                Ok(())
            }
            Self::Claimed { payer_reference } => {
                let reference = payer_reference.clone();
                *self = Self::Confirmed {
                    payer_reference: Some(reference),
                    confirmation_source: CONFIRMATION_SOURCE_OPERATOR,
                };
                Ok(())
            }
            Self::Confirmed { .. } => Err(EmvcoError::InvalidTransition(
                "payment is already confirmed".to_string(),
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn payment(rail: EmvcoRail) -> EmvcoPayment {
        EmvcoPayment {
            rail,
            account_id: match rail {
                EmvcoRail::PromptPay => "0066812345678".to_string(),
                EmvcoRail::VietQr => "1234567890".to_string(),
                EmvcoRail::PayNow => "200012345X".to_string(),
                _ => "MERCHANT-001".to_string(),
            },
            bank_bin: (rail == EmvcoRail::VietQr).then(|| "970436".to_string()),
            merchant_name: "SweepRoute Op".to_string(),
            merchant_city: "Bangkok".to_string(),
            amount_minor: Some(10_000),
            reference: "INV20260042".to_string(),
        }
    }

    #[test]
    fn crc16_matches_the_standard_check_value() {
        // CRC-16/CCITT-FALSE (the EMVCo checksum variant) has
        // the published check value 0x29B1 for "123456789".
        assert_eq!(crc16_ccitt(b"123456789"), 0x29B1);
    }

    #[test]
    fn every_rail_builds_a_crc_valid_payload() {
        for rail in EmvcoRail::all() {
            let payload = build_payload(&payment(rail)).expect("payload");
            assert!(verify_crc(&payload), "{} payload CRC", rail.as_str());
            assert!(payload.starts_with("000201010212"), "{}", rail.as_str());
            assert!(
                payload.contains(rail.currency_numeric()),
                "{}",
                rail.as_str()
            );
        }
    }

    #[test]
    fn promptpay_proxy_shapes_and_rejections() {
        let mut p = payment(EmvcoRail::PromptPay);
        p.account_id = "1234567890123".to_string();
        assert!(build_payload(&p).is_ok());
        p.account_id = "12345".to_string();
        assert!(build_payload(&p).is_err());
        let mut v = payment(EmvcoRail::VietQr);
        v.bank_bin = None;
        assert!(build_payload(&v).is_err());
    }

    #[test]
    fn fee_labels_never_call_paid_rails_free() {
        for rail in [EmvcoRail::DuitNow, EmvcoRail::QrPh, EmvcoRail::Qris] {
            assert!(
                rail.fee_reality().contains("NOT free"),
                "{} label must state NOT free",
                rail.as_str()
            );
        }
        assert!(EmvcoRail::Qris.fee_reality().contains("0.7%"));
        assert!(EmvcoRail::DuitNow.fee_reality().contains("0.35%"));
        assert!(EmvcoRail::QrPh.fee_reality().contains("1.34%"));
        assert!(EmvcoRail::PayNow.fee_reality().contains("31 December 2028"));
    }

    #[test]
    fn qris_static_to_dynamic_sets_amount_reference_and_crc() {
        let mut p = payment(EmvcoRail::Qris);
        p.amount_minor = None;
        let static_payload = build_payload(&p).expect("static");
        assert!(static_payload.contains("010211"));
        let dynamic = qris_static_to_dynamic(&static_payload, 25_000, "INV9").expect("dynamic");
        assert!(verify_crc(&dynamic));
        assert!(dynamic.contains("010212"));
        assert!(dynamic.contains("5406250.00"));
        assert!(dynamic.contains("INV9"));
        assert!(qris_static_to_dynamic("not-a-payload", 100, "INV9").is_err());
    }

    #[test]
    fn claim_never_confirms_and_operator_confirmation_is_labelled() {
        let mut state = RailPaymentState::Awaiting;
        assert_eq!(state.source_label(), None);
        state.submit_payer_reference("SLIP-123").expect("claim");
        assert_eq!(state.as_str(), "claimed");
        assert_eq!(
            state.source_label(),
            Some("payer-submitted reference (claim, not proof)")
        );
        state.confirm_by_operator().expect("confirm");
        assert_eq!(state.as_str(), "confirmed");
        assert_eq!(
            state.source_label(),
            Some("operator confirmation (operator's own bank app)")
        );
        assert!(state.confirm_by_operator().is_err());
        assert!(state.submit_payer_reference("X").is_err());
    }

    #[test]
    fn registration_starts_unverified() {
        let mut registration =
            EmvcoRegistration::register(EmvcoRail::DuitNow, "MID-1").expect("register");
        assert_eq!(registration.verification().as_str(), "unverified");
        registration.mark_verified_by_operator();
        assert_eq!(registration.verification().as_str(), "verified");
        assert!(EmvcoRegistration::register(EmvcoRail::Qris, " ").is_err());
    }
}
