//! Slovenia UPN QR (ZBS specification): the plain-text
//! 20-field record, the field 20 length total and the
//! ISO 8859-2 byte mapping. Split out of `super` for the
//! file cap.

use super::{char_len, ddmmyyyy};

// ---------------------------------------------------------------------------
// Slovenia: UPN QR (ZBS specification), plain-text 20-field record.
// ---------------------------------------------------------------------------

/// One UPN QR payment, in the registered-issuer bill pattern:
/// payer IBAN, payer reference, deposit/withdrawal flags, payment
/// date and the urgent flag stay empty, as the pattern requires.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpnPayment {
    pub payer_name: Option<String>,
    pub payer_street: Option<String>,
    pub payer_city: Option<String>,
    pub amount_minor: Option<u64>,
    pub purpose_code: String,
    pub purpose_text: String,
    pub deadline: Option<String>,
    pub recipient_iban: String,
    pub recipient_reference: String,
    pub recipient_name: String,
    pub recipient_street: Option<String>,
    pub recipient_city: Option<String>,
}

/// Map one character to its ISO 8859-2 byte. Returns None for a
/// character Latin-2 cannot store. The table follows ISO 8859-2:
/// the 0xA0-0xFF positions that differ from Latin-1 are listed
/// explicitly, the rest of the range is the identity.
fn iso8859_2_byte(c: char) -> Option<u8> {
    let cp = c as u32;
    if (0x20..=0x7E).contains(&cp) {
        return u8::try_from(cp).ok();
    }
    // Positions where Latin-2 differs from Latin-1: the Latin-2
    // character is listed here; the Latin-1 character at the same
    // position is not storable and falls through to None.
    let byte = match c {
        'Ą' => 0xA1,
        '˘' => 0xA2,
        'Ł' => 0xA3,
        'Ľ' => 0xA5,
        'Ś' => 0xA6,
        'Š' => 0xA9,
        'Ş' => 0xAA,
        'Ť' => 0xAB,
        'Ź' => 0xAC,
        'Ž' => 0xAE,
        'Ż' => 0xAF,
        'ą' => 0xB1,
        '˛' => 0xB2,
        'ł' => 0xB3,
        'ľ' => 0xB5,
        'ś' => 0xB6,
        'š' => 0xB9,
        'ş' => 0xBA,
        'ť' => 0xBB,
        'ź' => 0xBC,
        '˝' => 0xBD,
        'ž' => 0xBE,
        'ż' => 0xBF,
        'Ŕ' => 0xC0,
        'Ă' => 0xC3,
        'Ĺ' => 0xC5,
        'Ć' => 0xC6,
        'Č' => 0xC8,
        'Ę' => 0xCA,
        'Ě' => 0xCC,
        'Ď' => 0xCF,
        'Đ' => 0xD0,
        'Ń' => 0xD1,
        'Ň' => 0xD2,
        'Ő' => 0xD5,
        'Ř' => 0xD8,
        'Ů' => 0xD9,
        'Ű' => 0xDB,
        'Ţ' => 0xDE,
        'ŕ' => 0xE0,
        'ă' => 0xE3,
        'ĺ' => 0xE5,
        'ć' => 0xE6,
        'č' => 0xE8,
        'ę' => 0xEA,
        'ě' => 0xEC,
        'ď' => 0xEF,
        'đ' => 0xF0,
        'ń' => 0xF1,
        'ň' => 0xF2,
        'ő' => 0xF5,
        'ř' => 0xF8,
        'ů' => 0xF9,
        'ű' => 0xFB,
        'ţ' => 0xFE,
        '˙' => 0xFF,
        _ => {
            const DIFFERS: [u32; 56] = [
                0xA1, 0xA2, 0xA3, 0xA5, 0xA6, 0xA9, 0xAA, 0xAB, 0xAC, 0xAE, 0xAF, 0xB1, 0xB2, 0xB3,
                0xB5, 0xB6, 0xB9, 0xBA, 0xBB, 0xBC, 0xBD, 0xBE, 0xBF, 0xC0, 0xC3, 0xC5, 0xC6, 0xC8,
                0xCA, 0xCC, 0xCF, 0xD0, 0xD1, 0xD2, 0xD5, 0xD8, 0xD9, 0xDB, 0xDE, 0xE0, 0xE3, 0xE5,
                0xE6, 0xE8, 0xEA, 0xEC, 0xEF, 0xF0, 0xF1, 0xF2, 0xF5, 0xF8, 0xF9, 0xFB, 0xFE, 0xFF,
            ];
            if (0xA0..=0xFF).contains(&cp) && !DIFFERS.contains(&cp) {
                return u8::try_from(cp).ok();
            }
            return None;
        }
    };
    Some(byte)
}

/// The ISO 8859-2 byte length of a text, or the first character
/// Latin-2 cannot store.
fn iso8859_2_len(text: &str, field: &str) -> Result<usize, String> {
    let mut total = 0usize;
    for c in text.chars() {
        match iso8859_2_byte(c) {
            Some(_) => total += 1,
            None => {
                return Err(format!(
                    "{field} contains '{c}', which ISO 8859-2 cannot store"
                ))
            }
        }
    }
    Ok(total)
}

fn upn_text(value: &str, max: usize, field: &str) -> Result<(), String> {
    if char_len(value) > max {
        return Err(format!("{field} must be at most {max} characters"));
    }
    if value.trim() != value {
        return Err(format!("{field} must not have leading or trailing spaces"));
    }
    iso8859_2_len(value, field).map(|_| ())
}

/// Validate a Slovenian (SI) or ISO 11649 (RF) reference in the
/// no-spaces written form. SI model check digits depend on the
/// model and are the issuer's own system; the format is enforced
/// here, the RF checksum is enforced by the `sepa` crate.
pub fn validate_slovenian_reference(reference: &str) -> Result<(), String> {
    if let Some(rest) = reference.strip_prefix("SI") {
        let ok = (5..=26).contains(&reference.len())
            && rest.len() >= 3
            && rest.as_bytes()[..2].iter().all(u8::is_ascii_digit)
            && rest.bytes().all(|b| b.is_ascii_alphanumeric());
        if ok {
            return Ok(());
        }
        return Err(
            "an SI reference is SI plus a two-digit model plus up to 22 characters, no spaces"
                .to_string(),
        );
    }
    if reference.starts_with("RF") {
        return reference
            .parse::<sepa::reference::RfReference>()
            .map(|_| ())
            .map_err(|e| format!("RF reference is not valid: {e}"));
    }
    Err("reference must be a Slovenian SI reference or an ISO 11649 RF reference".to_string())
}

/// Build the 20-field UPN QR record. Every field is followed by a
/// line feed; field 20 is the length total of fields 1 to 19,
/// each counted with its line feed, in ISO 8859-2 bytes.
///
/// # Errors
/// Returns a clear message for invalid fields, text Latin-2
/// cannot store, or a record over the 411-character cap.
pub fn build_upn_record(payment: &UpnPayment) -> Result<String, String> {
    sepa::validate_iban(&payment.recipient_iban)
        .map_err(|e| format!("recipient IBAN is not valid: {e}"))?;
    validate_slovenian_reference(&payment.recipient_reference)?;
    if payment.purpose_code.len() != 4
        || !payment.purpose_code.bytes().all(|b| b.is_ascii_uppercase())
    {
        return Err("purpose code must be exactly four capital letters".to_string());
    }
    if let Some(d) = &payment.deadline {
        ddmmyyyy(d, "payment deadline")?;
    }
    let amount = match payment.amount_minor {
        Some(minor) => {
            if minor > 99_999_999_999 {
                return Err("amount must be at most 999999999.99 euro".to_string());
            }
            format!("{minor:011}")
        }
        None => String::new(),
    };
    for (value, max, field) in [
        (
            payment.payer_name.as_deref().unwrap_or_default(),
            33,
            "payer name",
        ),
        (
            payment.payer_street.as_deref().unwrap_or_default(),
            33,
            "payer street",
        ),
        (
            payment.payer_city.as_deref().unwrap_or_default(),
            33,
            "payer city",
        ),
        (payment.purpose_text.as_str(), 42, "purpose of payment"),
        (payment.recipient_name.as_str(), 33, "recipient name"),
        (
            payment.recipient_street.as_deref().unwrap_or_default(),
            33,
            "recipient street",
        ),
        (
            payment.recipient_city.as_deref().unwrap_or_default(),
            33,
            "recipient city",
        ),
    ] {
        upn_text(value, max, field)?;
    }
    let fields: Vec<String> = vec![
        "UPNQR".to_string(),
        String::new(),
        String::new(),
        String::new(),
        String::new(),
        payment.payer_name.clone().unwrap_or_default(),
        payment.payer_street.clone().unwrap_or_default(),
        payment.payer_city.clone().unwrap_or_default(),
        amount,
        String::new(),
        String::new(),
        payment.purpose_code.clone(),
        payment.purpose_text.clone(),
        payment.deadline.clone().unwrap_or_default(),
        payment.recipient_iban.clone(),
        payment.recipient_reference.clone(),
        payment.recipient_name.clone(),
        payment.recipient_street.clone().unwrap_or_default(),
        payment.recipient_city.clone().unwrap_or_default(),
    ];
    let mut total = 0usize;
    for field in &fields {
        total += iso8859_2_len(field, "UPN field")? + 1;
    }
    let mut record = String::new();
    for field in &fields {
        record.push_str(field);
        record.push('\n');
    }
    record.push_str(&format!("{total:03}"));
    record.push('\n');
    if record.chars().count() > 411 {
        return Err("UPN record exceeds the 411 character limit".to_string());
    }
    Ok(record)
}
