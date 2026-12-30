//! Europe transfer-QR pack (feature `fiat`): Czechia SPAYD,
//! Slovakia PAY by square, Slovenia UPN QR and Poland's ZBP
//! transfer QR. Hungary is PARKED with evidence: the documented
//! 2019 MNB QR format was retired (bank apps stopped reading it on
//! 1 September 2024) and today's qvik-QR has no public generation
//! spec (codes are issued centrally by GIRO's contracted
//! aggregator), so there is nothing lawful and working to build.
//!
//! Library-first accounting:
//! - SPAYD payload + canonical form: the `spayd` crate (0.2.2,
//!   Apache-2.0, crc32 feature only); the optional CRC32 field is
//!   computed over the crate's `canonic_representation()` with
//!   `crc32fast` and set as a field. Field validation beyond the
//!   crate's own (amount cap, symbol shapes) is the domain rule
//!   from the Czech Banking Association standard, hand-checked
//!   here.
//! - PAY by square: `bysqr` 0.3.1 was audited against the five
//!   published SBA test vectors and REJECTED (0 of 5 matched; its
//!   Amount type normalizes "1.00" to "1", so the published
//!   inputs cannot be expressed). The pipeline is built from SBA
//!   specification 1.2.0 sections 3.11-3.13: `crc32fast` for the
//!   sequence checksum, `liblzma` raw LZMA1 (LC 3, LP 0, PB 2,
//!   128 KiB dictionary, no .xz container) for compression, and
//!   `data-encoding` BASE32HEX_NOPAD for the wire form. The five
//!   published vectors are pinned byte for byte in the tests.
//!   Hand-rolled remainder: the tab-separated sequence builder
//!   and the wire framing (the domain rules; no reuse-grade
//!   crate exists after the bysqr rejection).
//! - UPN QR: no crate exists (SPEC-ONLY in the research). The
//!   20-field record, the field 20 length total and the
//!   ISO 8859-2 byte mapping are built from the ZBS specification
//!   text; IBAN and RF reference validation reuse the `sepa`
//!   crate, as the SEPA rail does.
//! - ZBP: no crate exists (SPEC-ONLY). The nine pipe-separated
//!   fields and the permitted-character table are built from the
//!   ZBP recommendation of December 2013, read directly; its
//!   three worked examples are pinned in the tests.
//!
//! Confirmation model is unchanged: a payload is a claim channel.
//! The payer's bank app pays the merchant's own account; the
//! payment is confirmed only through the shared claim -> owner
//! confirmation path, never automatically.

#[cfg(test)]
mod tests;

/// The four Europe rails, with the wire names used in routes,
/// storage and the dashboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EuropeRailKind {
    Spayd,
    PayBySquare,
    Upn,
    Zbp,
}

impl EuropeRailKind {
    #[must_use]
    pub fn wire_name(self) -> &'static str {
        match self {
            Self::Spayd => "spayd",
            Self::PayBySquare => "paybysquare",
            Self::Upn => "upn",
            Self::Zbp => "zbp",
        }
    }

    /// Parse a rail wire name from a route segment.
    ///
    /// # Errors
    /// Returns an error naming the accepted rails for any other
    /// value.
    pub fn from_wire_name(value: &str) -> Result<Self, String> {
        match value {
            "spayd" => Ok(Self::Spayd),
            "paybysquare" => Ok(Self::PayBySquare),
            "upn" => Ok(Self::Upn),
            "zbp" => Ok(Self::Zbp),
            other => Err(format!(
                "unknown Europe rail '{other}' (accepted: spayd, paybysquare, upn, zbp)"
            )),
        }
    }
}

/// Honest fee label for SPAYD (Czechia), verbatim in the API and
/// the dashboard.
pub const SPAYD_FEE_REALITY: &str = "QR Platba (SPAYD): free at scheme level. No scheme fee is charged for a Czech transfer QR code and the full amount reaches the merchant's account. The operator's own bank tariff for the incoming transfer can still apply; that tariff is set by the bank, not by the scheme.";

/// Honest fee label for PAY by square (Slovakia).
pub const PAYBYSQUARE_FEE_REALITY: &str = "PAY by square: free at scheme level. No scheme fee is charged for a Slovak transfer QR code and the full amount reaches the merchant's account. The operator's own bank tariff for the incoming transfer can still apply; that tariff is set by the bank, not by the scheme.";

/// Honest fee label for UPN QR (Slovenia).
pub const UPN_FEE_REALITY: &str = "UPN QR: free at scheme level. No scheme fee is charged for a Slovenian UPN QR code and the full amount reaches the merchant's account. The operator's own bank tariff for the incoming transfer can still apply; that tariff is set by the bank, not by the scheme.";

/// Honest fee label for the ZBP transfer QR (Poland).
pub const ZBP_FEE_REALITY: &str = "Polish transfer QR (ZBP recommendation): free at scheme level. No scheme fee is charged for the transfer QR code and the full amount reaches the merchant's account. The operator's own bank tariff for the incoming transfer can still apply. BLIK is a separate paid acquirer product and is not this rail.";

/// The fee label for one rail.
#[must_use]
pub fn fee_reality(kind: EuropeRailKind) -> &'static str {
    match kind {
        EuropeRailKind::Spayd => SPAYD_FEE_REALITY,
        EuropeRailKind::PayBySquare => PAYBYSQUARE_FEE_REALITY,
        EuropeRailKind::Upn => UPN_FEE_REALITY,
        EuropeRailKind::Zbp => ZBP_FEE_REALITY,
    }
}

fn digits_only(value: &str, max: usize, field: &str) -> Result<(), String> {
    if value.is_empty() || value.len() > max || !value.bytes().all(|b| b.is_ascii_digit()) {
        return Err(format!(
            "{field} must be 1 to {max} digits, got {} characters",
            value.chars().count()
        ));
    }
    Ok(())
}

fn char_len(value: &str) -> usize {
    value.chars().count()
}

/// Validate a decimal amount text (dot decimal separator,
/// positive) allowing at most `fraction_digits` fraction
/// digits. This is the one amount-text rule for every rail
/// that carries the caller's rendering into a payload: the
/// Europe pack, SPEI and Egypt pass two fraction digits, the
/// Gulf pack passes the rail's own scale (three for the
/// Kuwaiti dinar). The caller's rendering is carried, never
/// reformatted. (The KHQR rail keeps its own validator: it
/// trims whitespace and has no length cap, so its rule is
/// deliberately not this one.)
///
/// # Errors
/// Returns a message for a malformed or non-positive amount.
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

/// Convert a validated decimal amount text to minor units
/// at the given fraction scale (100 at two digits, 1000 at
/// three), exactly, refusing sub-minor precision.
///
/// # Errors
/// Returns a message for a malformed or overflowing amount.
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

fn yyyymmdd(value: &str, field: &str) -> Result<(), String> {
    let bytes = value.as_bytes();
    let ok = bytes.len() == 8
        && bytes.iter().all(u8::is_ascii_digit)
        && (1..=12).contains(&value[4..6].parse::<u32>().unwrap_or(0))
        && (1..=31).contains(&value[6..8].parse::<u32>().unwrap_or(0));
    if ok {
        Ok(())
    } else {
        Err(format!("{field} must be a date as YYYYMMDD, got '{value}'"))
    }
}

fn ddmmyyyy(value: &str, field: &str) -> Result<(), String> {
    let parts: Vec<&str> = value.split('.').collect();
    let ok = parts.len() == 3
        && parts[0].len() == 2
        && parts[1].len() == 2
        && parts[2].len() == 4
        && parts.iter().all(|p| p.bytes().all(|b| b.is_ascii_digit()))
        && (1..=31).contains(&parts[0].parse::<u32>().unwrap_or(0))
        && (1..=12).contains(&parts[1].parse::<u32>().unwrap_or(0));
    if ok {
        Ok(())
    } else {
        Err(format!(
            "{field} must be a date as DD.MM.YYYY, got '{value}'"
        ))
    }
}

// ---------------------------------------------------------------------------
// Czechia: SPAYD (QR Platba), via the spayd crate.
// ---------------------------------------------------------------------------

/// One SPAYD payment, in ČBA standard field terms.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpaydPayment {
    pub account_iban: String,
    pub bic: Option<String>,
    pub amount_text: String,
    pub currency: String,
    pub rf_reference: Option<String>,
    pub variable_symbol: Option<String>,
    pub constant_symbol: Option<String>,
    pub specific_symbol: Option<String>,
    pub due_date: Option<String>,
    pub message: Option<String>,
    pub recipient_name: Option<String>,
    pub instant: bool,
}

/// Build the SPAYD payload, including the optional CRC32 field.
///
/// # Errors
/// Returns a clear message for any field outside the ČBA Table 3
/// limits.
pub fn build_spayd_payload(payment: &SpaydPayment) -> Result<String, String> {
    sepa::validate_iban(&payment.account_iban)
        .map_err(|e| format!("account IBAN is not valid: {e}"))?;
    let account = match &payment.bic {
        Some(bic) => {
            if bic.len() > 11 || !bic.bytes().all(|b| b.is_ascii_alphanumeric()) {
                return Err("BIC must be 8 or 11 letters or digits".to_string());
            }
            format!("{}+{}", payment.account_iban, bic)
        }
        None => payment.account_iban.clone(),
    };
    if account.len() > 46 {
        return Err("ACC (IBAN plus BIC) must be at most 46 characters".to_string());
    }
    validate_amount_text_for(&payment.amount_text, 2)?;
    let amount = rust_decimal::Decimal::from_str_exact(&payment.amount_text)
        .map_err(|_| "amount is not an exact decimal".to_string())?;
    if amount > rust_decimal::Decimal::from(9_999_999u32) + rust_decimal::Decimal::new(99, 2) {
        return Err("SPAYD amount must be at most 9999999.99".to_string());
    }
    if payment.currency.len() != 3 || !payment.currency.bytes().all(|b| b.is_ascii_uppercase()) {
        return Err("currency must be exactly three upper-case letters".to_string());
    }
    if let Some(rf) = &payment.rf_reference {
        digits_only(rf, 16, "RF reference")?;
    }
    for (value, field) in [
        (&payment.variable_symbol, "X-VS"),
        (&payment.constant_symbol, "X-KS"),
        (&payment.specific_symbol, "X-SS"),
    ] {
        if let Some(v) = value {
            digits_only(v, 10, field)?;
        }
    }
    if let Some(d) = &payment.due_date {
        yyyymmdd(d, "DT due date")?;
    }
    if let Some(m) = &payment.message {
        if char_len(m) > 60 {
            return Err("MSG must be at most 60 characters".to_string());
        }
    }
    if let Some(n) = &payment.recipient_name {
        if char_len(n) > 35 {
            return Err("RN must be at most 35 characters".to_string());
        }
    }
    let mut fields: Vec<(&str, String)> = vec![
        ("ACC", account),
        ("AM", payment.amount_text.clone()),
        ("CC", payment.currency.clone()),
    ];
    if let Some(v) = &payment.rf_reference {
        fields.push(("RF", v.clone()));
    }
    if let Some(v) = &payment.variable_symbol {
        fields.push(("X-VS", v.clone()));
    }
    if let Some(v) = &payment.constant_symbol {
        fields.push(("X-KS", v.clone()));
    }
    if let Some(v) = &payment.specific_symbol {
        fields.push(("X-SS", v.clone()));
    }
    if let Some(v) = &payment.due_date {
        fields.push(("DT", v.clone()));
    }
    if let Some(v) = &payment.message {
        fields.push(("MSG", v.clone()));
    }
    if let Some(v) = &payment.recipient_name {
        fields.push(("RN", v.clone()));
    }
    if payment.instant {
        fields.push(("PT", "IP".to_string()));
    }
    let mut spayd = spayd::Spayd::new_v1_0(fields);
    let crc = crc32fast::hash(spayd.canonic_representation().as_bytes());
    spayd.set_field("CRC32", format!("{crc:08X}"));
    spayd
        .validate()
        .map_err(|e| format!("SPAYD validation failed: {e}"))?;
    Ok(spayd.to_string())
}

// ---------------------------------------------------------------------------
// Slovakia: PAY by square (SBA specification 1.2.0), spec pipeline.
// ---------------------------------------------------------------------------

/// One PAY by square payment. The beneficiary name is required:
/// specification 1.2.0 made it mandatory from 1 April 2025.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PayBySquarePayment {
    pub amount_text: String,
    pub currency: String,
    pub due_date: Option<String>,
    pub variable_symbol: Option<String>,
    pub constant_symbol: Option<String>,
    pub specific_symbol: Option<String>,
    pub originator_reference: Option<String>,
    pub note: Option<String>,
    pub iban: String,
    pub bic: Option<String>,
    pub beneficiary_name: String,
    pub beneficiary_address1: Option<String>,
    pub beneficiary_address2: Option<String>,
}

fn tab_safe(value: &str) -> String {
    // A tab inside a value would shift every following field; the
    // reference implementations replace it with a space.
    value.replace('\t', " ")
}

/// Build the tab-separated PAY by square data sequence (spec
/// 1.2.0 Table 15 order, one payment, one bank account).
///
/// # Errors
/// Returns a clear message for invalid fields or a sequence over
/// the 550-character QR cap.
pub fn paybysquare_sequence(payment: &PayBySquarePayment) -> Result<String, String> {
    validate_amount_text_for(&payment.amount_text, 2)?;
    if payment.currency.len() != 3 || !payment.currency.bytes().all(|b| b.is_ascii_uppercase()) {
        return Err("currency must be exactly three upper-case letters".to_string());
    }
    sepa::validate_iban(&payment.iban).map_err(|e| format!("IBAN is not valid: {e}"))?;
    if payment.beneficiary_name.trim().is_empty() {
        return Err("beneficiary name is required (PAY by square specification 1.2.0)".to_string());
    }
    for (value, field) in [
        (&payment.variable_symbol, "VariableSymbol"),
        (&payment.constant_symbol, "ConstantSymbol"),
        (&payment.specific_symbol, "SpecificSymbol"),
    ] {
        if let Some(v) = value {
            digits_only(v, 10, field)?;
        }
    }
    let has_symbols = payment.variable_symbol.is_some()
        || payment.constant_symbol.is_some()
        || payment.specific_symbol.is_some();
    if has_symbols && payment.originator_reference.is_some() {
        return Err(
            "OriginatorsReferenceInformation cannot be combined with payment symbols".to_string(),
        );
    }
    if let Some(d) = &payment.due_date {
        yyyymmdd(d, "PaymentDueDate")?;
    }
    if let Some(n) = &payment.note {
        if char_len(n) > 140 {
            return Err("PaymentNote must be at most 140 characters".to_string());
        }
    }
    let fields: Vec<String> = vec![
        String::new(),
        "1".to_string(),
        "1".to_string(),
        payment.amount_text.clone(),
        payment.currency.clone(),
        payment.due_date.clone().unwrap_or_default(),
        payment.variable_symbol.clone().unwrap_or_default(),
        payment.constant_symbol.clone().unwrap_or_default(),
        payment.specific_symbol.clone().unwrap_or_default(),
        payment.originator_reference.clone().unwrap_or_default(),
        payment.note.as_deref().map(tab_safe).unwrap_or_default(),
        "1".to_string(),
        payment.iban.clone(),
        payment.bic.clone().unwrap_or_default(),
        "0".to_string(),
        "0".to_string(),
        tab_safe(&payment.beneficiary_name),
        payment
            .beneficiary_address1
            .as_deref()
            .map(tab_safe)
            .unwrap_or_default(),
        payment
            .beneficiary_address2
            .as_deref()
            .map(tab_safe)
            .unwrap_or_default(),
    ];
    let sequence = fields.join("\t");
    if sequence.chars().count() > 550 {
        return Err("PAY by square sequence exceeds the 550 character QR limit".to_string());
    }
    Ok(sequence)
}

/// Encode one data sequence into the PAY by square wire form:
/// CRC32 (4 little-endian bytes) prepended to the sequence, raw
/// LZMA1 compression (spec 1.2.0 section 3.11), the 4-nibble
/// header plus 2-byte little-endian length, base32hex without
/// padding (section 3.13).
///
/// # Errors
/// Returns a message if compression fails.
pub fn paybysquare_encode(sequence: &str) -> Result<String, String> {
    use std::io::Write;
    let mut payload = crc32fast::hash(sequence.as_bytes()).to_le_bytes().to_vec();
    payload.extend_from_slice(sequence.as_bytes());
    let mut options = liblzma::stream::LzmaOptions::new_preset(6)
        .map_err(|e| format!("LZMA options failed: {e:?}"))?;
    options
        .literal_context_bits(3)
        .literal_position_bits(0)
        .position_bits(2)
        .dict_size(128 * 1024);
    let mut filters = liblzma::stream::Filters::new();
    filters.lzma1(&options);
    let stream = liblzma::stream::Stream::new_raw_encoder(&filters)
        .map_err(|e| format!("LZMA encoder failed: {e:?}"))?;
    let mut encoder = liblzma::write::XzEncoder::new_stream(Vec::new(), stream);
    encoder
        .write_all(&payload)
        .map_err(|e| format!("LZMA write failed: {e}"))?;
    let compressed = encoder
        .finish()
        .map_err(|e| format!("LZMA finish failed: {e}"))?;
    let length = u16::try_from(payload.len())
        .map_err(|_| "PAY by square payload is too large".to_string())?;
    let mut wire = vec![0u8, 0u8];
    wire.extend_from_slice(&length.to_le_bytes());
    wire.extend_from_slice(&compressed);
    Ok(data_encoding::BASE32HEX_NOPAD.encode(&wire))
}

/// Build the full PAY by square payload for one payment.
///
/// # Errors
/// Returns the sequence or pipeline error.
pub fn build_paybysquare_payload(payment: &PayBySquarePayment) -> Result<String, String> {
    paybysquare_encode(&paybysquare_sequence(payment)?)
}

/// Slovenia UPN QR lives in its own submodule (file cap).
mod upn;

pub use upn::{build_upn_record, UpnPayment};
// ---------------------------------------------------------------------------
// Poland: ZBP transfer QR (ZBP recommendation, December 2013).
// ---------------------------------------------------------------------------

/// One ZBP transfer-QR payment. `amount_minor` is grosze; None
/// writes 000000, which lets the payer type the amount.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ZbpPayment {
    pub recipient_id: Option<String>,
    pub account_nrb: String,
    pub amount_minor: Option<u64>,
    pub recipient_name: String,
    pub title: String,
}

/// Whether one character is in the ZBP recommendation's
/// permitted set: Latin letters including the Polish diacritics,
/// digits, space, and `, . / \ - @ # & * _`.
fn zbp_char_allowed(c: char) -> bool {
    if c.is_ascii_alphanumeric() || c == ' ' {
        return true;
    }
    if matches!(
        c,
        'ą' | 'ć'
            | 'ę'
            | 'ł'
            | 'ń'
            | 'ó'
            | 'ś'
            | 'ź'
            | 'ż'
            | 'Ą'
            | 'Ć'
            | 'Ę'
            | 'Ł'
            | 'Ń'
            | 'Ó'
            | 'Ś'
            | 'Ź'
            | 'Ż'
    ) {
        return true;
    }
    matches!(
        c,
        ',' | '.' | '/' | '\\' | '-' | '@' | '#' | '&' | '*' | '_'
    )
}

fn zbp_text(value: &str, max: usize, field: &str) -> Result<(), String> {
    if value.is_empty() || char_len(value) > max {
        return Err(format!("{field} must be 1 to {max} characters"));
    }
    for c in value.chars() {
        if !zbp_char_allowed(c) {
            return Err(format!(
                "{field} contains '{c}', which the ZBP permitted character set does not allow"
            ));
        }
    }
    Ok(())
}

/// Build the nine-field pipe-separated ZBP payload. The three
/// reserve fields are always empty in an ordinary transfer.
///
/// # Errors
/// Returns a clear message for invalid fields or a payload over
/// the 160-character cap.
pub fn build_zbp_payload(payment: &ZbpPayment) -> Result<String, String> {
    if let Some(id) = &payment.recipient_id {
        digits_only(id, 10, "recipient ID (NIP)")?;
        if id.len() != 10 {
            return Err("recipient ID (NIP) must be exactly 10 digits".to_string());
        }
    }
    if payment.account_nrb.len() != 26 || !payment.account_nrb.bytes().all(|b| b.is_ascii_digit()) {
        return Err("account number (NRB) must be exactly 26 digits".to_string());
    }
    let amount = match payment.amount_minor {
        Some(minor) => {
            if minor > 999_999 {
                return Err(
                    "amount must be at most 999999 grosze in the six-digit field".to_string(),
                );
            }
            format!("{minor:06}")
        }
        None => "000000".to_string(),
    };
    zbp_text(&payment.recipient_name, 20, "recipient name")?;
    zbp_text(&payment.title, 32, "payment title")?;
    let payload = format!(
        "{}|PL|{}|{}|{}|{}|||",
        payment.recipient_id.as_deref().unwrap_or_default(),
        payment.account_nrb,
        amount,
        payment.recipient_name,
        payment.title
    );
    if payload.chars().count() > 160 {
        return Err("ZBP payload exceeds the 160 character limit".to_string());
    }
    Ok(payload)
}

/// Registrations: one per rail, held in the fiat route state
/// exactly like the KHQR rail's registrations. A registration
/// records an account identity the operator or merchant already
/// holds at his bank; the node issues nothing.
mod registrations;

pub use registrations::{
    select_registration, EuropeRegistration, PayBySquareRegistration, SpaydRegistration,
    UpnRegistration, ZbpRegistration,
};
