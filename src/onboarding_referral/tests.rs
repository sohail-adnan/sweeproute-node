//! Tests for onboarding referral codes and top-up intents.

use uuid::Uuid;

use super::{OnboardingReferralError, ReferralCode, TopUpIntent};

fn merchant_id() -> Uuid {
    Uuid::from_u128(42)
}

fn intent(amount_minor: i64) -> Result<TopUpIntent, OnboardingReferralError> {
    TopUpIntent::new(
        merchant_id(),
        None,
        amount_minor,
        "USD",
        "operator-7",
        "operator",
        1_700_000_000,
    )
}

#[test]
fn a_generated_code_round_trips_through_parse() {
    let code = ReferralCode::generate(merchant_id()).expect("code must generate");
    assert!(code.as_str().starts_with("SR-"));
    assert_eq!(code.as_str().len(), "SR-".len() + 8 + 1 + 1);
    let parsed = ReferralCode::parse(code.as_str()).expect("own code must parse");
    assert_eq!(parsed, code);
    // Generation is deterministic for one merchant and differs
    // for another merchant.
    assert_eq!(
        ReferralCode::generate(merchant_id()).expect("code must generate"),
        code
    );
    assert_ne!(
        ReferralCode::generate(Uuid::from_u128(43)).expect("code must generate"),
        code
    );
}

#[test]
fn a_bad_checksum_is_refused() {
    let code = ReferralCode::generate(merchant_id()).expect("code must generate");
    let text = code.as_str();
    // Flip the checksum character to a different alphabet symbol.
    let replacement = if text.ends_with('0') { '1' } else { '0' };
    let forged = format!("{}{replacement}", &text[..text.len() - 1]);
    assert_eq!(
        ReferralCode::parse(&forged),
        Err(OnboardingReferralError::BadReferralChecksum)
    );
    // Bad shapes are refused too.
    assert_eq!(
        ReferralCode::parse("not-a-code"),
        Err(OnboardingReferralError::BadReferralFormat)
    );
    assert_eq!(
        ReferralCode::parse("SR-IOU00000-0"),
        Err(OnboardingReferralError::BadReferralFormat)
    );
    assert_eq!(
        ReferralCode::generate(Uuid::nil()),
        Err(OnboardingReferralError::NilMerchant)
    );
}

#[test]
fn a_top_up_intent_records_its_maker_fields() {
    let code = ReferralCode::generate(merchant_id()).expect("code must generate");
    let top_up = TopUpIntent::new(
        merchant_id(),
        Some(code.clone()),
        25_000,
        "USD",
        "  operator-7 ",
        "operator",
        1_700_000_000,
    )
    .expect("intent must record");
    assert_eq!(top_up.merchant_id(), merchant_id());
    assert_eq!(top_up.referral_code(), Some(&code));
    assert_eq!(top_up.amount_minor(), 25_000);
    assert_eq!(top_up.currency(), "USD");
    assert_eq!(top_up.made_by(), "operator-7");
    assert_eq!(top_up.maker_role(), "operator");
    assert_eq!(top_up.recorded_at_unix(), 1_700_000_000);
}

#[test]
fn zero_and_negative_top_up_amounts_are_refused() {
    assert_eq!(intent(0), Err(OnboardingReferralError::ZeroTopUpAmount));
    assert_eq!(
        intent(-100),
        Err(OnboardingReferralError::NegativeTopUpAmount { amount_minor: -100 })
    );
}

#[test]
fn a_top_up_without_maker_or_currency_shape_is_refused() {
    assert!(matches!(
        TopUpIntent::new(merchant_id(), None, 100, "usd", "op", "operator", 0),
        Err(OnboardingReferralError::InvalidCurrency)
    ));
    assert!(matches!(
        TopUpIntent::new(merchant_id(), None, 100, "USD", "  ", "operator", 0),
        Err(OnboardingReferralError::MissingMaker)
    ));
    assert!(matches!(
        TopUpIntent::new(merchant_id(), None, 100, "USD", "op", "", 0),
        Err(OnboardingReferralError::MissingMakerRole)
    ));
    assert!(matches!(
        TopUpIntent::new(Uuid::nil(), None, 100, "USD", "op", "operator", 0),
        Err(OnboardingReferralError::NilMerchant)
    ));
}
