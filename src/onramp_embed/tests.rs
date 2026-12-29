//! Unit tests for the on-ramp boundary: fee-bearer parsing, the
//! chain/asset pins, exact amount conversion and the session
//! state machine. Provider wire behaviour is proven in
//! `transak::tests` against recorded fixtures.

use std::str::FromStr;

use rust_decimal::Decimal;

use super::{
    apply_provider_status, asset_for_chain, crypto_amount_to_minor, FeeBearer, ProviderOrderStatus,
    SessionStatus,
};

#[test]
fn fee_bearer_defaults_to_payer_and_refuses_garbage() {
    assert_eq!(FeeBearer::from_config(None).unwrap(), FeeBearer::Payer);
    assert_eq!(
        FeeBearer::from_config(Some("payer")).unwrap(),
        FeeBearer::Payer
    );
    assert_eq!(
        FeeBearer::from_config(Some(" merchant ")).unwrap(),
        FeeBearer::Merchant
    );
    // A money setting never falls back silently.
    assert!(FeeBearer::from_config(Some("split")).is_err());
}

#[test]
fn only_the_two_shared_core_chains_route() {
    assert_eq!(asset_for_chain(8453), Some(("USDC", "base", 6)));
    assert_eq!(asset_for_chain(56), Some(("USDT", "bsc", 6)));
    assert_eq!(asset_for_chain(1), None);
    assert_eq!(asset_for_chain(97), None);
    assert_eq!(asset_for_chain(84532), None);
}

#[test]
fn amount_conversion_is_exact_or_refused() {
    let ten_five = Decimal::from_str("10.5").unwrap();
    assert_eq!(crypto_amount_to_minor(ten_five, 6), Some(10_500_000));
    let dust = Decimal::from_str("0.0000001").unwrap();
    assert_eq!(crypto_amount_to_minor(dust, 6), None);
    let negative = Decimal::from_str("-1").unwrap();
    assert_eq!(crypto_amount_to_minor(negative, 6), None);
    let zero = Decimal::ZERO;
    assert_eq!(crypto_amount_to_minor(zero, 6), Some(0));
}

#[test]
fn state_machine_happy_path_and_idempotent_settled() {
    assert_eq!(
        apply_provider_status(SessionStatus::Created, ProviderOrderStatus::Settled).unwrap(),
        SessionStatus::ProviderSettled
    );
    assert_eq!(
        apply_provider_status(SessionStatus::ProviderSettled, ProviderOrderStatus::Settled)
            .unwrap(),
        SessionStatus::ProviderSettled
    );
    assert_eq!(
        apply_provider_status(SessionStatus::Created, ProviderOrderStatus::Pending).unwrap(),
        SessionStatus::Created
    );
    assert_eq!(
        apply_provider_status(SessionStatus::Created, ProviderOrderStatus::Unknown).unwrap(),
        SessionStatus::Created
    );
}

#[test]
fn state_machine_terminal_states_refuse_events() {
    for state in [
        SessionStatus::Closed,
        SessionStatus::Failed,
        SessionStatus::Expired,
        SessionStatus::Refunded,
    ] {
        assert!(
            apply_provider_status(state, ProviderOrderStatus::Settled).is_err(),
            "{state:?} must refuse provider events"
        );
    }
}

#[test]
fn state_machine_money_surprises_go_to_review() {
    // A refund after the provider claimed delivery is never a
    // silent state change.
    assert_eq!(
        apply_provider_status(
            SessionStatus::ProviderSettled,
            ProviderOrderStatus::Refunded
        )
        .unwrap(),
        SessionStatus::NeedsReview
    );
    assert_eq!(
        apply_provider_status(SessionStatus::ProviderSettled, ProviderOrderStatus::Failed).unwrap(),
        SessionStatus::NeedsReview
    );
    // Review is sticky.
    assert_eq!(
        apply_provider_status(SessionStatus::NeedsReview, ProviderOrderStatus::Settled).unwrap(),
        SessionStatus::NeedsReview
    );
}

#[test]
fn state_machine_plain_endings() {
    assert_eq!(
        apply_provider_status(SessionStatus::Created, ProviderOrderStatus::Failed).unwrap(),
        SessionStatus::Failed
    );
    assert_eq!(
        apply_provider_status(SessionStatus::Created, ProviderOrderStatus::Expired).unwrap(),
        SessionStatus::Expired
    );
    assert_eq!(
        apply_provider_status(SessionStatus::Created, ProviderOrderStatus::Refunded).unwrap(),
        SessionStatus::Refunded
    );
}

#[test]
fn session_status_strings_round_trip() {
    for status in [
        SessionStatus::Created,
        SessionStatus::ProviderSettled,
        SessionStatus::Closed,
        SessionStatus::NeedsReview,
        SessionStatus::Failed,
        SessionStatus::Expired,
        SessionStatus::Refunded,
    ] {
        assert_eq!(SessionStatus::parse(status.as_str()), Some(status));
    }
    assert_eq!(SessionStatus::parse("paid"), None);
}
