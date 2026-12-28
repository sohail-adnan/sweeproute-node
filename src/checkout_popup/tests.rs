//! Tests for the checkout popup/embed snippet builder.

use super::{build_embed_url, render_embed_snippet, CheckoutPopupError};

const ALLOWLIST: &[&str] = &[
    "https://pay.example.com",
    "https://checkout.example.org:8443",
];

#[test]
fn builds_the_embed_url_and_snippet_for_an_allowlisted_origin() {
    let url =
        build_embed_url(ALLOWLIST, "https://pay.example.com", "inv-001").expect("url must build");
    assert_eq!(url.as_str(), "https://pay.example.com/pay/inv-001");
    let snippet = render_embed_snippet(ALLOWLIST, "https://pay.example.com", "inv-001")
        .expect("snippet must build");
    assert!(snippet.starts_with("<iframe src=\"https://pay.example.com/pay/inv-001\""));
    assert!(snippet.contains("title=\"SweepRoute checkout\""));
    assert!(!snippet.contains("<script"));
}

#[test]
fn refuses_origins_that_are_not_allowlisted_or_not_https() {
    assert_eq!(
        build_embed_url(ALLOWLIST, "https://evil.example.net", "inv-001"),
        Err(CheckoutPopupError::OriginNotAllowed)
    );
    // A different port is a different origin.
    assert_eq!(
        build_embed_url(ALLOWLIST, "https://pay.example.com:8443", "inv-001"),
        Err(CheckoutPopupError::OriginNotAllowed)
    );
    assert_eq!(
        build_embed_url(ALLOWLIST, "http://pay.example.com", "inv-001"),
        Err(CheckoutPopupError::NotHttps)
    );
    assert_eq!(
        build_embed_url(&[], "https://pay.example.com", "inv-001"),
        Err(CheckoutPopupError::EmptyAllowlist)
    );
}

#[test]
fn refuses_credentials_path_query_and_fragment_in_the_origin() {
    assert_eq!(
        build_embed_url(ALLOWLIST, "https://user:pass@pay.example.com", "inv-001"),
        Err(CheckoutPopupError::CredentialsInOrigin)
    );
    assert_eq!(
        build_embed_url(ALLOWLIST, "https://pay.example.com/app", "inv-001"),
        Err(CheckoutPopupError::OriginHasPathQueryOrFragment)
    );
    assert_eq!(
        build_embed_url(ALLOWLIST, "https://pay.example.com/?next=1", "inv-001"),
        Err(CheckoutPopupError::OriginHasPathQueryOrFragment)
    );
    assert_eq!(
        build_embed_url(ALLOWLIST, "https://pay.example.com/#top", "inv-001"),
        Err(CheckoutPopupError::OriginHasPathQueryOrFragment)
    );
}

#[test]
fn percent_encodes_the_invoice_id_as_one_url_segment() {
    let url = build_embed_url(ALLOWLIST, "https://pay.example.com", "inv 1/2?x=1#frag")
        .expect("url must build");
    let text = url.as_str();
    assert!(!text.contains(' '));
    assert!(!text.contains('#'));
    assert!(!text.contains("?x=1"));
    assert!(text.contains("%20"), "space must be encoded: {text}");
    // The id stays a single trailing segment after pay/.
    let tail = text
        .strip_prefix("https://pay.example.com/pay/")
        .expect("canonical prefix");
    assert!(!tail.contains('/'), "slash must not split segments: {text}");
    let snippet = render_embed_snippet(ALLOWLIST, "https://pay.example.com", "inv 1/2?x=1#frag")
        .expect("snippet must build");
    assert!(!snippet.contains("inv 1/2"));
}

#[test]
fn refuses_an_empty_invoice_id() {
    assert_eq!(
        build_embed_url(ALLOWLIST, "https://pay.example.com", "  "),
        Err(CheckoutPopupError::EmptyInvoiceId)
    );
}
