//! UPI native rail payload (feature `fiat`, off by default).
//!
//! India UPI is a bank-to-bank rail with an open payload standard:
//! a `upi://pay` URI carrying the payee's virtual payment address
//! (VPA), the payee name, the amount, the currency and a unique
//! transaction reference. Every UPI app (BHIM, PhonePe, Paytm,
//! WhatsApp Pay, Google Pay) pays the same standard payload by
//! NPCI mandate; this module builds that payload and nothing else.
//! It integrates with the UPI standard only, never with any app's
//! private API.
//!
//! The operator registers his own bank account's VPA; money moves
//! bank to bank and never passes through this node. Confirmation
//! is therefore not something this module can observe: the state
//! machine in the database layer knows only `awaiting_payment`,
//! `utr_reported` (the payer submitted a UTR number; a claim, not
//! a verification) and `operator_confirmed` (the operator checked
//! his own bank app and confirmed, recorded as an audited action).
//! Nothing here or in the API layer calls a UTR "verified".

use qrcode::{render::svg, EcLevel, QrCode};

/// Why a UPI payload or field was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpiError {
    /// The VPA is not a plausible UPI address.
    InvalidVpa(String),
    /// The payee name is empty or too long.
    InvalidPayeeName,
    /// The amount was zero or negative.
    InvalidAmount,
    /// The transaction reference is malformed.
    InvalidTxnRef,
    /// The UTR is not the 12-digit UPI reference shape.
    InvalidUtr,
    /// The QR encoder refused the payload.
    QrEncode(String),
}

impl std::fmt::Display for UpiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidVpa(why) => write!(f, "invalid UPI VPA: {why}"),
            Self::InvalidPayeeName => write!(f, "invalid UPI payee name"),
            Self::InvalidAmount => write!(f, "invalid UPI amount"),
            Self::InvalidTxnRef => write!(f, "invalid UPI transaction reference"),
            Self::InvalidUtr => write!(f, "invalid UPI UTR"),
            Self::QrEncode(why) => write!(f, "UPI QR encode failed: {why}"),
        }
    }
}

impl std::error::Error for UpiError {}

/// Validate and normalise a UPI virtual payment address.
///
/// Conservative shape rules: exactly one `@`; a local part of
/// letters, digits, dots, hyphens and underscores that neither
/// starts nor ends with a dot and has no doubled dot; a handle of
/// letters and digits starting with a letter. Returns the trimmed
/// address unchanged apart from surrounding whitespace: VPAs are
/// case-insensitive in practice but the operator's own spelling is
/// what his bank issued, so it is preserved.
///
/// # Errors
/// Returns [`UpiError::InvalidVpa`] for any other shape.
pub fn validate_vpa(raw: &str) -> Result<String, UpiError> {
    let vpa = raw.trim();
    if vpa.is_empty() || vpa.len() > 100 {
        return Err(UpiError::InvalidVpa("length out of range".to_string()));
    }
    let mut parts = vpa.split('@');
    let (Some(local), Some(handle), None) = (parts.next(), parts.next(), parts.next()) else {
        return Err(UpiError::InvalidVpa(
            "must contain exactly one @".to_string(),
        ));
    };
    if local.is_empty()
        || local.len() > 64
        || !local
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
        || local.starts_with('.')
        || local.ends_with('.')
        || local.contains("..")
    {
        return Err(UpiError::InvalidVpa("malformed local part".to_string()));
    }
    if handle.len() < 2
        || handle.len() > 32
        || !handle.bytes().all(|b| b.is_ascii_alphanumeric())
        || !handle.as_bytes()[0].is_ascii_alphabetic()
    {
        return Err(UpiError::InvalidVpa("malformed handle".to_string()));
    }
    Ok(vpa.to_string())
}

/// Validate a payee display name for the `pn` parameter.
///
/// # Errors
/// Returns [`UpiError::InvalidPayeeName`] when the trimmed name is
/// empty, over 50 characters, or carries control characters.
pub fn validate_payee_name(raw: &str) -> Result<String, UpiError> {
    let name = raw.trim();
    if name.is_empty() || name.chars().count() > 50 || name.chars().any(char::is_control) {
        return Err(UpiError::InvalidPayeeName);
    }
    Ok(name.to_string())
}

/// Validate a transaction reference for the `tr` parameter:
/// 1 to 35 ASCII alphanumeric characters (the NPCI limit).
///
/// # Errors
/// Returns [`UpiError::InvalidTxnRef`] for any other shape.
pub fn validate_txn_ref(raw: &str) -> Result<String, UpiError> {
    let txn_ref = raw.trim();
    if txn_ref.is_empty()
        || txn_ref.len() > 35
        || !txn_ref.bytes().all(|b| b.is_ascii_alphanumeric())
    {
        return Err(UpiError::InvalidTxnRef);
    }
    Ok(txn_ref.to_string())
}

/// The transaction reference for one invoice, derived from its id
/// so it is unique per invoice and stable across renders: `SR`
/// plus the id's 32 hex digits is 34 characters, inside the NPCI
/// 35-character limit.
#[must_use]
pub fn txn_ref_for_invoice(invoice_id: uuid::Uuid) -> String {
    format!("SR{}", invoice_id.simple())
}

/// Validate a payer-submitted UPI UTR: exactly 12 digits. A valid
/// shape proves nothing about payment; it only lets the value be
/// recorded so the operator can match it against his bank app.
///
/// # Errors
/// Returns [`UpiError::InvalidUtr`] for any other shape.
pub fn validate_utr(raw: &str) -> Result<String, UpiError> {
    let utr = raw.trim();
    if utr.len() != 12 || !utr.bytes().all(|b| b.is_ascii_digit()) {
        return Err(UpiError::InvalidUtr);
    }
    Ok(utr.to_string())
}

/// Percent-encode one query value. Everything outside the RFC 3986
/// unreserved set is encoded, so a payee name with spaces or an
/// `&` can never break out of its own parameter.
fn encode_query_value(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                out.push(char::from(byte));
            }
            _ => {
                out.push('%');
                out.push(
                    char::from_digit(u32::from(byte) >> 4, 16)
                        .unwrap_or('0')
                        .to_ascii_uppercase(),
                );
                out.push(
                    char::from_digit(u32::from(byte) & 0xf, 16)
                        .unwrap_or('0')
                        .to_ascii_uppercase(),
                );
            }
        }
    }
    out
}

/// Format a minor-unit amount (paise) as the rupee string the UPI
/// `am` parameter carries: always two decimal places.
fn format_amount_minor(amount_minor: i64) -> String {
    let rupees = amount_minor / 100;
    let paise = amount_minor % 100;
    format!("{rupees}.{paise:02}")
}

/// Build the standard `upi://pay` payload for one invoice.
///
/// The amount is the invoice's fiat amount in paise; the currency
/// is always INR (UPI settles in rupees); `tr` is the invoice's
/// unique transaction reference; `tn` is a short note naming the
/// platform and the reference so the payer's bank app shows what
/// the payment is for.
///
/// # Errors
/// Returns [`UpiError`] for an invalid VPA, payee name, amount or
/// transaction reference.
pub fn build_upi_payload(
    vpa: &str,
    payee_name: &str,
    amount_minor: i64,
    txn_ref: &str,
) -> Result<String, UpiError> {
    let vpa = validate_vpa(vpa)?;
    let payee_name = validate_payee_name(payee_name)?;
    if amount_minor <= 0 {
        return Err(UpiError::InvalidAmount);
    }
    let txn_ref = validate_txn_ref(txn_ref)?;
    let note = format!("SweepRoute {txn_ref}");
    Ok(format!(
        "upi://pay?pa={}&pn={}&am={}&cu=INR&tr={}&tn={}",
        encode_query_value(&vpa),
        encode_query_value(&payee_name),
        format_amount_minor(amount_minor),
        encode_query_value(&txn_ref),
        encode_query_value(&note),
    ))
}

/// Render a UPI payload as an SVG QR code, the same encoder and
/// dimensions the crypto checkout uses (`qrcode` crate, SVG only).
///
/// # Errors
/// Returns [`UpiError::QrEncode`] when the encoder refuses the
/// payload.
pub fn render_upi_qr_svg(payload: &str) -> Result<String, UpiError> {
    let code = QrCode::with_error_correction_level(payload.as_bytes(), EcLevel::M)
        .map_err(|e| UpiError::QrEncode(e.to_string()))?;
    Ok(code
        .render::<svg::Color>()
        .min_dimensions(220, 220)
        .quiet_zone(true)
        .dark_color(svg::Color("#000000"))
        .light_color(svg::Color("#ffffff"))
        .build())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vpa_accepts_bank_and_app_handles() {
        for ok in [
            "merchant@okhdfcbank",
            "shop.name@paytm",
            "a1-b_c@okaxis",
            "  spaced@okicici  ",
        ] {
            assert!(validate_vpa(ok).is_ok(), "must accept {ok}");
        }
        assert_eq!(
            validate_vpa("  spaced@okicici  ").expect("trim"),
            "spaced@okicici"
        );
    }

    #[test]
    fn vpa_rejects_malformed_addresses() {
        for bad in [
            "",
            "no-at-sign",
            "two@@signs",
            "@okhdfc",
            "local@",
            ".dot@okhdfc",
            "dot.@okhdfc",
            "do..ts@okhdfc",
            "has space@okhdfc",
            "local@9bank",
            "local@ok hdfc",
        ] {
            assert!(validate_vpa(bad).is_err(), "must reject {bad:?}");
        }
    }

    #[test]
    fn payload_matches_upi_standard_shape() {
        let payload = build_upi_payload("merchant@okhdfcbank", "Test Shop", 10_050, "SRABC123")
            .expect("payload");
        assert_eq!(
            payload,
            "upi://pay?pa=merchant%40okhdfcbank&pn=Test%20Shop&am=100.50&cu=INR&tr=SRABC123&tn=SweepRoute%20SRABC123"
        );
    }

    #[test]
    fn payload_amount_formatting_is_exact() {
        assert_eq!(format_amount_minor(1), "0.01");
        assert_eq!(format_amount_minor(100), "1.00");
        assert_eq!(format_amount_minor(99_999), "999.99");
        assert_eq!(format_amount_minor(1_000_000), "10000.00");
        assert!(build_upi_payload("a@okaxis", "Shop", 0, "SR1").is_err());
        assert!(build_upi_payload("a@okaxis", "Shop", -5, "SR1").is_err());
    }

    #[test]
    fn payload_cannot_be_broken_out_of_by_name() {
        let payload = build_upi_payload("a@okaxis", "Evil&am=0.01", 500, "SR9").expect("payload");
        assert!(payload.contains("pn=Evil%26am%3D0.01"), "got {payload}");
        assert!(payload.contains("&am=5.00&"), "got {payload}");
    }

    #[test]
    fn txn_ref_is_unique_per_invoice_and_within_limit() {
        let a = txn_ref_for_invoice(uuid::Uuid::nil());
        let b = txn_ref_for_invoice(uuid::Uuid::max());
        assert_ne!(a, b);
        assert_eq!(a.len(), 34);
        assert!(validate_txn_ref(&a).is_ok());
    }

    #[test]
    fn utr_shape_is_twelve_digits_only() {
        assert_eq!(validate_utr("123456789012").expect("utr"), "123456789012");
        for bad in ["", "12345", "12345678901a", "1234567890123"] {
            assert!(validate_utr(bad).is_err(), "must reject {bad:?}");
        }
    }

    #[test]
    fn qr_svg_renders_for_a_real_payload() {
        let payload =
            build_upi_payload("merchant@okhdfcbank", "Test Shop", 100, "SR1").expect("payload");
        let svg = render_upi_qr_svg(&payload).expect("svg");
        assert!(svg.starts_with("<?xml"), "svg header missing: {svg:.40}");
        assert!(svg.contains("<svg"), "svg element missing");
    }
}
