//! Egypt IPN tests: the IPA safe rule (no invented
//! validation), the EG IBAN shape, the exact fee label, and
//! scope selection.

use super::*;
use crate::sepa_rail::VerificationState;

#[test]
fn ipa_safe_rule_stores_exactly_as_entered() {
    // Case is never changed and no character or length rule
    // is invented: mixed case and dots pass exactly as given.
    let address = EgyptAddress::from_form("ipa", "Ahmed.Shop@instapay").expect("ipa");
    assert_eq!(address.value(), "Ahmed.Shop@instapay");
    assert_eq!(address.form_name(), "ipa");
    // The suffix rule and the non-empty name rule are the
    // only shape rules.
    assert!(EgyptAddress::from_form("ipa", "shop@other").is_err());
    assert!(EgyptAddress::from_form("ipa", "@instapay").is_err());
    assert!(EgyptAddress::from_form("ipa", "a@b@instapay").is_err());
    assert!(EgyptAddress::from_form("ipa", "shop@INSTAPAY").is_ok());
}

#[test]
fn other_address_forms() {
    let mobile = EgyptAddress::from_form("mobile", "01001234567").expect("mobile");
    assert_eq!(mobile.form_name(), "mobile");
    assert!(EgyptAddress::from_form("mobile", "0100-123").is_err());
    let account = EgyptAddress::from_form("account", "1234567890123").expect("account");
    assert_eq!(account.form_name(), "account");
    let iban = EgyptAddress::from_form("iban", "EG530001002480000001234567890").expect("eg iban");
    assert_eq!(iban.form_name(), "iban");
    assert!(EgyptAddress::from_form("iban", "EG53000100248000000123456789").is_err());
    assert!(EgyptAddress::from_form("iban", "EG540001002480000001234567890").is_err());
    assert!(EgyptAddress::from_form("wallet", "x").is_err());
}

#[test]
fn fee_label_is_the_exact_researched_words() {
    assert_eq!(
        EGYPT_FEE_REALITY,
        "The sender pays 0.1% of the amount (minimum EGP 0.50, maximum EGP 20). The receiver pays nothing."
    );
    assert!(EGYPT_LIMIT_NOTE.contains("EGP 70,000"));
    assert!(EGYPT_IPA_NOTE.contains("cannot be typed"));
}

#[test]
fn registration_starts_unverified_and_selects_by_scope() {
    let operator = EgyptRegistration::register_scoped(
        EgyptAddress::from_form("ipa", "shop@instapay").expect("ipa"),
        "Shop Cairo",
        RailAccountScope::Operator,
    )
    .expect("operator");
    assert_eq!(operator.verification(), VerificationState::Unverified);
    let merchant = EgyptRegistration::register_scoped(
        EgyptAddress::from_form("mobile", "01001234567").expect("mobile"),
        "Merchant Giza",
        RailAccountScope::Merchant("m-1".to_string()),
    )
    .expect("merchant");
    let all = vec![operator, merchant];
    let chosen = select_registration(&all, Some("m-1")).expect("merchant first");
    assert_eq!(chosen.address().value(), "01001234567");
    let chosen = select_registration(&all, Some("other")).expect("operator fallback");
    assert_eq!(chosen.address().value(), "shop@instapay");
    let mut verified = chosen.clone();
    verified.mark_verified_by_operator();
    assert_eq!(verified.verification(), VerificationState::Verified);
}

#[test]
fn instruction_carries_the_researched_fields() {
    let registration = EgyptRegistration::register_scoped(
        EgyptAddress::from_form("ipa", "shop@instapay").expect("ipa"),
        "Shop Cairo",
        RailAccountScope::Operator,
    )
    .expect("register");
    let instruction = registration
        .instruction_for("inv-eg-1", "250.00")
        .expect("instruction");
    assert_eq!(instruction.address.value(), "shop@instapay");
    assert_eq!(instruction.beneficiary_name, "Shop Cairo");
    assert_eq!(instruction.amount_text, "250.00");
    assert_eq!(instruction.reference, "inv-eg-1");
    assert!(registration.instruction_for("inv-1", "0").is_err());
}
