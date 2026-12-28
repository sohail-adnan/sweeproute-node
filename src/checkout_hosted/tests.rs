//! Tests for the hosted checkout page renderer.

use super::{
    escape_html, format_amount, render_hosted_checkout_page, CheckoutHostedError,
    HostedCheckoutInvoice,
};

fn sample_invoice() -> HostedCheckoutInvoice {
    HostedCheckoutInvoice {
        invoice_id: "inv-001".to_string(),
        amount_minor: 123_456,
        token_decimals: 2,
        token_symbol: "USDC".to_string(),
        payment_address: "0x1000000000000000000000000000000000000001".to_string(),
        expires_at_unix: 2_000,
    }
}

#[test]
fn renders_a_self_contained_page_with_amount_token_address_and_expiry() {
    let page = render_hosted_checkout_page(&sample_invoice(), 1_000).expect("page must render");
    assert!(page.contains("1234.56 USDC"));
    assert!(page.contains("0x1000000000000000000000000000000000000001"));
    assert!(page.contains("2000"));
    assert!(page.contains("inv-001"));
    // Self-contained and script-free: no external asset references.
    assert!(!page.contains("<script"));
    assert!(!page.contains("<link"));
    assert!(!page.contains("src="));
    assert!(!page.contains("http://"));
    assert!(!page.contains("https://"));
}

#[test]
fn escapes_html_in_every_interpolated_text_field() {
    assert_eq!(
        escape_html("<a href=\"x\">&'</a>"),
        "&lt;a href=&quot;x&quot;&gt;&amp;&#39;&lt;/a&gt;"
    );
    let mut invoice = sample_invoice();
    invoice.token_symbol = "<script>alert(1)</script>".to_string();
    invoice.payment_address = "\"><img src=x>".to_string();
    let page = render_hosted_checkout_page(&invoice, 1_000).expect("page must render");
    assert!(!page.contains("<script>alert(1)</script>"));
    assert!(page.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
    assert!(!page.contains("\"><img src=x>"));
    assert!(page.contains("&quot;&gt;&lt;img src=x&gt;"));
}

#[test]
fn refuses_an_expired_invoice_at_and_after_expiry() {
    assert_eq!(
        render_hosted_checkout_page(&sample_invoice(), 2_000),
        Err(CheckoutHostedError::Expired)
    );
    assert_eq!(
        render_hosted_checkout_page(&sample_invoice(), 2_001),
        Err(CheckoutHostedError::Expired)
    );
    assert!(render_hosted_checkout_page(&sample_invoice(), 1_999).is_ok());
}

#[test]
fn formats_amounts_from_minor_units() {
    assert_eq!(format_amount(0, 2), "0.00");
    assert_eq!(format_amount(100, 2), "1.00");
    assert_eq!(format_amount(123_456, 2), "1234.56");
    assert_eq!(format_amount(5, 2), "0.05");
    assert_eq!(format_amount(42, 0), "42");
    assert_eq!(format_amount(1_000_000, 6), "1.000000");
    assert_eq!(format_amount(15, 1), "1.5");
}

#[test]
fn refuses_empty_fields_and_excess_decimals() {
    let mut invoice = sample_invoice();
    invoice.payment_address = "  ".to_string();
    assert_eq!(
        render_hosted_checkout_page(&invoice, 1_000),
        Err(CheckoutHostedError::EmptyField("payment_address"))
    );
    let mut invoice = sample_invoice();
    invoice.token_decimals = 19;
    assert_eq!(
        render_hosted_checkout_page(&invoice, 1_000),
        Err(CheckoutHostedError::InvalidDecimals(19))
    );
}
