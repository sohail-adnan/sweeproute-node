//! Alert field extraction (pure, domain rules): amount,
//! currency, payer name and payment reference out of a
//! verified alert's body text.
//!
//! No library parses bank alert formats (checked in the
//! packet's library research: the maintained crates cover
//! payload formats like EMVCo and SEPA statements, not
//! free-text bank alerts), so the extraction rules live here
//! as labelled patterns over the `regex` library. The rules
//! are conservative by design: only labelled references
//! (`UTR:`, `Ref No:`, `Transaction Id:`) are taken as a
//! payment reference, and a missing field stays missing —
//! the matcher (packet G3) sends partial evidence to the
//! review queue instead of guessing.

use std::sync::LazyLock;

use regex::Regex;

/// The fields one verified alert can carry into matching.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExtractedFields {
    pub amount_minor: Option<i64>,
    pub currency: Option<String>,
    pub payer_name: Option<String>,
    pub payment_ref: Option<String>,
}

// The patterns are compile-time constants; an `Option` keeps
// a hypothetical pattern error from ever panicking in
// production (extraction simply finds nothing).
static AMOUNT_CODE_AFTER: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(INR|AED|USD|EUR|GBP|SAR|QAR|KWD|BHD|OMR|SGD|AUD|PKR|BDT|LKR)\s*([0-9][0-9,]*(?:\.[0-9]{1,2})?)").ok()
});
static AMOUNT_CODE_BEFORE: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r"(?i)\b([0-9][0-9,]*\.[0-9]{2})\s*(INR|AED|USD|EUR|GBP|SAR|QAR|KWD|BHD|OMR|SGD|AUD|PKR|BDT|LKR)\b").ok()
});
static AMOUNT_RUPEE: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"(?:₹|\bRs\.?)\s*([0-9][0-9,]*(?:\.[0-9]{1,2})?)").ok());
static AMOUNT_SYMBOL: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"([$€£])\s*([0-9][0-9,]*(?:\.[0-9]{1,2})?)").ok());
static REFERENCE_LABELLED: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\b(?:UTR|RRN|UPI\s*Ref(?:erence)?|Ref(?:erence)?(?:\s*(?:No|Number|Id))?|Txn(?:\s*Id)?|Transaction\s*(?:Id|Reference))\s*[:#]?\s*([A-Za-z0-9][A-Za-z0-9\-]{5,34})",
    )
    .ok()
});
static PAYER_LABELLED: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\b(?:received from|credited by|payment from|paid by|from|by)\s+([A-Za-z][A-Za-z .']{2,60}?)(?:\s+on\s|\s+via\s|[.,;\n]|$)",
    )
    .ok()
});

fn captures<'a>(re: &'a LazyLock<Option<Regex>>, text: &'a str) -> Option<regex::Captures<'a>> {
    re.as_ref().and_then(|re| re.captures(text))
}

/// Parse a decimal amount string ("1,000.00", "250.5",
/// "100") into minor units. Rejects anything that is not a
/// plain non-negative decimal.
fn amount_minor(text: &str) -> Option<i64> {
    let cleaned = text.replace(',', "");
    let (whole, frac) = match cleaned.split_once('.') {
        Some((whole, frac)) => (whole, frac),
        None => (cleaned.as_str(), ""),
    };
    if whole.is_empty() || !whole.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    if frac.len() > 2 || !frac.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let whole: i64 = whole.parse().ok()?;
    let frac_padded = format!("{frac:0<2}");
    let frac_value: i64 = if frac.is_empty() {
        0
    } else {
        frac_padded.parse().ok()?
    };
    whole.checked_mul(100)?.checked_add(frac_value)
}

fn symbol_currency(symbol: &str) -> Option<&'static str> {
    match symbol {
        "$" => Some("USD"),
        "€" => Some("EUR"),
        "£" => Some("GBP"),
        _ => None,
    }
}

/// Extract the match fields from one verified alert body.
/// Subject text may be prepended by the caller; extraction
/// is order-stable (the first labelled amount wins).
#[must_use]
pub fn extract(text: &str) -> ExtractedFields {
    let mut fields = ExtractedFields::default();
    if let Some(caps) = captures(&AMOUNT_CODE_AFTER, text) {
        fields.currency = caps.get(1).map(|m| m.as_str().to_uppercase());
        fields.amount_minor = caps.get(2).and_then(|m| amount_minor(m.as_str()));
    } else if let Some(caps) = captures(&AMOUNT_CODE_BEFORE, text) {
        fields.amount_minor = caps.get(1).and_then(|m| amount_minor(m.as_str()));
        fields.currency = caps.get(2).map(|m| m.as_str().to_uppercase());
    } else if let Some(caps) = captures(&AMOUNT_RUPEE, text) {
        fields.currency = Some("INR".to_string());
        fields.amount_minor = caps.get(1).and_then(|m| amount_minor(m.as_str()));
    } else if let Some(caps) = captures(&AMOUNT_SYMBOL, text) {
        fields.currency = caps
            .get(1)
            .and_then(|m| symbol_currency(m.as_str()))
            .map(str::to_string);
        fields.amount_minor = caps.get(2).and_then(|m| amount_minor(m.as_str()));
    }
    if fields.amount_minor.is_none() {
        fields.currency = None;
    }
    if let Some(caps) = captures(&REFERENCE_LABELLED, text) {
        fields.payment_ref = caps.get(1).map(|m| m.as_str().trim().to_string());
    }
    if let Some(caps) = captures(&PAYER_LABELLED, text) {
        let name = caps.get(1).map(|m| m.as_str().trim().to_string());
        if let Some(name) = name.filter(|n| n.len() >= 3 && !n.to_lowercase().starts_with("your "))
        {
            fields.payer_name = Some(name);
        }
    }
    fields
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hdfc_style_alert_extracts_all_fields() {
        let fields = extract(
            "You received INR 1,000.00 from TEST PAYER. UTR: HDFC123456789012. \
             Your available balance is INR 5,000.00.",
        );
        assert_eq!(fields.amount_minor, Some(100_000));
        assert_eq!(fields.currency.as_deref(), Some("INR"));
        assert_eq!(fields.payment_ref.as_deref(), Some("HDFC123456789012"));
        assert_eq!(fields.payer_name.as_deref(), Some("TEST PAYER"));
    }

    #[test]
    fn rupee_symbol_and_ref_no_extract() {
        let fields = extract(
            "Rs. 250.50 credited to your account by JANE DOE on 29 Dec. Ref No: 123456789012",
        );
        assert_eq!(fields.amount_minor, Some(25_050));
        assert_eq!(fields.currency.as_deref(), Some("INR"));
        assert_eq!(fields.payment_ref.as_deref(), Some("123456789012"));
        assert_eq!(fields.payer_name.as_deref(), Some("JANE DOE"));
    }

    #[test]
    fn amount_before_code_and_symbol_forms() {
        let before = extract("Payment of 100.50 AED received.");
        assert_eq!(before.amount_minor, Some(10_050));
        assert_eq!(before.currency.as_deref(), Some("AED"));
        let symbol = extract("You got $42.00 today.");
        assert_eq!(symbol.amount_minor, Some(4_200));
        assert_eq!(symbol.currency.as_deref(), Some("USD"));
    }

    #[test]
    fn unlabelled_numbers_are_not_references() {
        let fields = extract("Call 1800 123 4567 for help. Balance INR 10.00.");
        assert_eq!(fields.payment_ref, None);
        assert_eq!(fields.amount_minor, Some(1_000));
    }

    #[test]
    fn garbage_amounts_stay_missing() {
        let fields = extract("INR abc is not an amount.");
        assert_eq!(fields.amount_minor, None);
        assert_eq!(fields.currency, None);
    }
}
