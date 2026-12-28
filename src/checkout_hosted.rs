//! Hosted checkout page renderer (feature `checkout-hosted`, off by
//! default: no page renderer and no behaviour change in a default or
//! minimal build).
//!
//! Scope of this packet is one self-contained hosted payment page:
//! given typed invoice inputs, render a single HTML document that a
//! customer can open to see how much to pay, in which token, to
//! which address, and by when. The page carries no JavaScript, no
//! external assets (no linked styles, scripts, fonts or images) and
//! no secret of any kind — every value it shows is a public payment
//! instruction the customer is meant to see.
//!
//! No new library is used: rendering is `std` string building only,
//! with every interpolated text value passed through
//! [`escape_html`]. Amounts are numeric and formatted by
//! [`format_amount`], never interpolated raw. Money rules stay in
//! `sweeproute-core`; this module only formats an amount that the
//! caller already computed, in minor units with a decimal count.
//!
//! Fail-closed contract: an expired invoice is refused (no page is
//! produced), as are empty or control-carrying text fields and a
//! decimal count above 18. Expiry is compared against a caller
//! supplied `now_unix`, so the check is deterministic and testable
//! without reading a clock here.

use std::fmt;

/// Typed inputs for one hosted checkout page. All text fields are
/// treated as untrusted for rendering: they are validated for shape
/// here and HTML-escaped at render time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostedCheckoutInvoice {
    /// Invoice identifier shown on the page (escaped).
    pub invoice_id: String,
    /// Amount in the token's minor units, as already computed by the
    /// caller. This module never does money arithmetic beyond
    /// placing the decimal point for display.
    pub amount_minor: u64,
    /// Number of decimal places in `amount_minor` (0 to 18).
    pub token_decimals: u32,
    /// Token symbol shown next to the amount, for example `USDC`
    /// (escaped).
    pub token_symbol: String,
    /// Public payment address the customer pays to (escaped).
    pub payment_address: String,
    /// Expiry time as seconds since the Unix epoch. The page shows
    /// this number; it is never rendered from an unescaped string.
    pub expires_at_unix: u64,
}

/// Render the self-contained hosted payment page for `invoice`.
///
/// Returns [`CheckoutHostedError::Expired`] when
/// `invoice.expires_at_unix <= now_unix`, so an expired invoice can
/// never produce a page that invites payment.
pub fn render_hosted_checkout_page(
    invoice: &HostedCheckoutInvoice,
    now_unix: u64,
) -> Result<String, CheckoutHostedError> {
    validate_text("invoice_id", &invoice.invoice_id)?;
    validate_text("token_symbol", &invoice.token_symbol)?;
    validate_text("payment_address", &invoice.payment_address)?;
    if invoice.token_decimals > 18 {
        return Err(CheckoutHostedError::InvalidDecimals(invoice.token_decimals));
    }
    if invoice.expires_at_unix <= now_unix {
        return Err(CheckoutHostedError::Expired);
    }
    let amount = format_amount(invoice.amount_minor, invoice.token_decimals);
    let invoice_id = escape_html(&invoice.invoice_id);
    let token = escape_html(&invoice.token_symbol);
    let address = escape_html(&invoice.payment_address);
    let expires = invoice.expires_at_unix;
    Ok(format!(
        "<!doctype html>\n\
         <html lang=\"en\">\n\
         <head>\n\
         <meta charset=\"utf-8\">\n\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
         <title>Pay invoice {invoice_id}</title>\n\
         <style>body{{font-family:system-ui,sans-serif;margin:2rem auto;max-width:36rem;padding:0 1rem}}code{{word-break:break-all}}</style>\n\
         </head>\n\
         <body>\n\
         <main>\n\
         <h1>Pay invoice {invoice_id}</h1>\n\
         <p>Amount: <strong>{amount} {token}</strong></p>\n\
         <p>Pay to: <code>{address}</code></p>\n\
         <p>Token: {token}</p>\n\
         <p>Expires at (Unix seconds): {expires}</p>\n\
         </main>\n\
         </body>\n\
         </html>\n"
    ))
}

/// Format `amount_minor` with `decimals` decimal places, for
/// example `format_amount(123_456, 2)` is `1234.56` and
/// `format_amount(5, 2)` is `0.05`. No thousands separators are
/// added, so the text is unambiguous to copy.
#[must_use]
pub fn format_amount(amount_minor: u64, decimals: u32) -> String {
    if decimals == 0 {
        return amount_minor.to_string();
    }
    // decimals is capped at 18 by the renderer; for a direct call
    // above 19 the divisor would overflow, so fall back to the raw
    // minor-unit text rather than panicking.
    if decimals > 19 {
        return amount_minor.to_string();
    }
    let scale = 10u64.pow(decimals);
    let whole = amount_minor / scale;
    let fraction = amount_minor % scale;
    format!("{whole}.{fraction:0width$}", width = decimals as usize)
}

/// Escape the five HTML-significant characters in `raw` so a value
/// can be placed in element text or a double-quoted attribute
/// without breaking out of it: `&` first, then `<`, `>`, `"` and
/// `'`.
#[must_use]
pub fn escape_html(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

/// Refuse empty text and text carrying control characters, which
/// have no place in a symbol, address or identifier on the page.
fn validate_text(field: &'static str, value: &str) -> Result<(), CheckoutHostedError> {
    if value.trim().is_empty() {
        return Err(CheckoutHostedError::EmptyField(field));
    }
    if value.chars().any(char::is_control) {
        return Err(CheckoutHostedError::ControlCharacters(field));
    }
    Ok(())
}

/// Why a hosted checkout page could not be rendered. Every variant
/// is a refusal: no page is produced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CheckoutHostedError {
    /// The invoice had already expired at `now_unix`.
    Expired,
    /// A required text field was empty or only whitespace.
    EmptyField(&'static str),
    /// A text field carried control characters.
    ControlCharacters(&'static str),
    /// The decimal count was above the supported maximum of 18.
    InvalidDecimals(u32),
}

impl fmt::Display for CheckoutHostedError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Expired => f.write_str("invoice has expired; hosted page refused"),
            Self::EmptyField(field) => write!(f, "hosted page field must not be empty: {field}"),
            Self::ControlCharacters(field) => {
                write!(f, "hosted page field carries control characters: {field}")
            }
            Self::InvalidDecimals(decimals) => {
                write!(f, "token decimals must be at most 18, got {decimals}")
            }
        }
    }
}

impl std::error::Error for CheckoutHostedError {}

#[cfg(test)]
mod tests;
