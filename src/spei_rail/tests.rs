//! SPEI tests. The three CLABE vectors are the research's
//! worked examples for the Banxico Circular 12/2018 Annex 4
//! algorithm, each verified step by step there.

use super::*;
use crate::sepa_rail::VerificationState;

#[test]
fn clabe_vectors_from_banxico_algorithm() {
    // Sample CLABE: sum 69, check digit 1.
    assert!(validate_clabe("002010077777777771").is_ok());
    // Sum 82, check digit 8.
    assert!(validate_clabe("012345678901234568").is_ok());
    // Sum 61, check digit 9.
    assert!(validate_clabe("032180000118359719").is_ok());
}

#[test]
fn clabe_refusals() {
    assert!(
        validate_clabe("002010077777777772").is_err(),
        "bad check digit"
    );
    assert!(validate_clabe("0020100777777777").is_err(), "too short");
    assert!(validate_clabe("00201007777777777a").is_err(), "not digits");
    assert!(validate_clabe("").is_err(), "empty");
}

#[test]
fn numeric_reference_is_seven_digits_and_deterministic() {
    let reference = spei_numeric_reference("inv-1001");
    assert_eq!(reference.len(), 7);
    assert!(reference.bytes().all(|b| b.is_ascii_digit()));
    assert_eq!(reference, spei_numeric_reference("inv-1001"));
    assert_ne!(reference, spei_numeric_reference("inv-1002"));
}

#[test]
fn concept_is_capped_at_forty_characters() {
    let concept = spei_concept("a-very-long-invoice-identifier-for-a-big-order-123456");
    assert_eq!(concept.chars().count(), 40);
    assert_eq!(spei_concept("inv-1"), "Invoice inv-1");
}

#[test]
fn registration_starts_unverified_and_selects_by_scope() {
    let operator = SpeiRegistration::register("002010077777777771", "Tienda SA").expect("op");
    assert_eq!(operator.verification(), VerificationState::Unverified);
    let merchant = SpeiRegistration::register_scoped(
        "012345678901234568",
        "Merchant Uno",
        RailAccountScope::Merchant("m-1".to_string()),
    )
    .expect("merchant");
    let all = vec![operator, merchant];
    let chosen = select_registration(&all, Some("m-1")).expect("merchant first");
    assert_eq!(chosen.clabe(), "012345678901234568");
    let chosen = select_registration(&all, Some("other")).expect("operator fallback");
    assert_eq!(chosen.clabe(), "002010077777777771");
    let mut verified = chosen.clone();
    verified.mark_verified_by_operator();
    assert_eq!(verified.verification(), VerificationState::Verified);
}

#[test]
fn instruction_carries_the_researched_fields() {
    let registration =
        SpeiRegistration::register("002010077777777771", "Tienda SA").expect("register");
    let instruction = registration
        .instruction_for("inv-1001", "1250.50")
        .expect("instruction");
    assert_eq!(instruction.clabe, "002010077777777771");
    assert_eq!(instruction.beneficiary_name, "Tienda SA");
    assert_eq!(instruction.amount_text, "1250.50");
    assert_eq!(instruction.numeric_reference.len(), 7);
    assert_eq!(instruction.concept, "Invoice inv-1001");
    assert!(registration.instruction_for("inv-1", "0").is_err());
    assert!(SPEI_FEE_REALITY.contains("SPEI: free"));
}
