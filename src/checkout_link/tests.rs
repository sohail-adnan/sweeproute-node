//! Tests for the hosted payment link builder.

use uuid::Uuid;

use super::{CheckoutLinkError, HostedPaymentLink};

fn sample_id() -> Uuid {
    Uuid::parse_str("123e4567-e89b-12d3-a456-426614174000").expect("sample uuid")
}

#[test]
fn builds_the_canonical_link_under_a_plain_base() {
    let link =
        HostedPaymentLink::new("https://pay.example.com", sample_id()).expect("link must build");
    assert_eq!(
        link.as_str(),
        "https://pay.example.com/pay/123e4567-e89b-12d3-a456-426614174000"
    );
    assert_eq!(link.payment_id(), sample_id());
}

#[test]
fn keeps_a_base_path_as_a_prefix() {
    let link = HostedPaymentLink::new("https://pay.example.com/app/", sample_id())
        .expect("link must build");
    assert_eq!(
        link.as_str(),
        "https://pay.example.com/app/pay/123e4567-e89b-12d3-a456-426614174000"
    );
}

#[test]
fn parse_round_trips_a_built_link() {
    let built =
        HostedPaymentLink::new("https://pay.example.com", sample_id()).expect("link must build");
    let parsed = HostedPaymentLink::parse(built.as_str()).expect("link must parse");
    assert_eq!(parsed, built);
}

#[test]
fn refuses_a_plain_http_base() {
    assert_eq!(
        HostedPaymentLink::new("http://pay.example.com", sample_id()),
        Err(CheckoutLinkError::NotHttps)
    );
}

#[test]
fn refuses_credentials_query_and_fragment_in_the_base() {
    assert_eq!(
        HostedPaymentLink::new("https://user:pass@pay.example.com", sample_id()),
        Err(CheckoutLinkError::CredentialsInBase)
    );
    assert_eq!(
        HostedPaymentLink::new("https://pay.example.com/?next=1", sample_id()),
        Err(CheckoutLinkError::BaseHasQueryOrFragment)
    );
    assert_eq!(
        HostedPaymentLink::new("https://pay.example.com/#top", sample_id()),
        Err(CheckoutLinkError::BaseHasQueryOrFragment)
    );
}

#[test]
fn refuses_the_nil_payment_id_and_non_addresses() {
    assert_eq!(
        HostedPaymentLink::new("https://pay.example.com", Uuid::nil()),
        Err(CheckoutLinkError::NilPaymentId)
    );
    assert!(matches!(
        HostedPaymentLink::new("not an address", sample_id()),
        Err(CheckoutLinkError::InvalidBase(_))
    ));
}

#[test]
fn parse_refuses_links_without_the_pay_uuid_tail() {
    assert_eq!(
        HostedPaymentLink::parse("https://pay.example.com/pay/not-a-uuid"),
        Err(CheckoutLinkError::BadLinkShape)
    );
    assert_eq!(
        HostedPaymentLink::parse(
            "https://pay.example.com/charge/123e4567-e89b-12d3-a456-426614174000"
        ),
        Err(CheckoutLinkError::BadLinkShape)
    );
    assert_eq!(
        HostedPaymentLink::parse("http://pay.example.com/pay/123e4567-e89b-12d3-a456-426614174000"),
        Err(CheckoutLinkError::NotHttps)
    );
}
