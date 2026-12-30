//! Gulf alias pack domain tests: the per-rail address
//! forms, the bank-terms gate, the exact fee labels
//! (Aani UNPRICED, never "free"), and the KWD
//! three-fraction-digit amount scale.

use super::*;
use crate::europe_rails::{amount_text_to_minor_for, validate_amount_text_for};

fn aani_tag_registration() -> GulfRegistration {
    let address = GulfAddress::from_form(GulfRail::Aani, "tag", "shop.tag.001")
        .expect("merchant tag address");
    GulfRegistration::register_scoped(
        GulfRail::Aani,
        address,
        "Shop Dubai",
        RailAccountScope::Operator,
    )
    .expect("registration")
}

#[test]
fn aani_fee_label_is_the_exact_researched_words_and_unpriced() {
    assert_eq!(
        GulfRail::Aani.fee_reality(),
        "Aani the platform is fee-free. Your price is set by your bank or payment service provider. There is no published Aani tariff."
    );
    // UNPRICED is its own status, never folded into free.
    assert_eq!(GulfRail::Aani.price_status(), "unpriced");
    assert_eq!(GulfRail::Wamd.price_status(), "free");
    assert_eq!(
        GulfRail::Wamd.fee_reality(),
        "Free. KD 1 to KD 1,000 per transfer."
    );
    assert!(GulfRail::Fawran.fee_reality().contains("QAR 0.50"));
    assert!(GulfRail::Sarie.fee_reality().contains("SAR 0.50"));
}

#[test]
fn address_forms_are_per_rail_and_stored_as_entered() {
    // Aani: tag, mobile, email, IBAN.
    assert_eq!(
        GulfAddress::from_form(GulfRail::Aani, "tag", "MyTag")
            .expect("tag")
            .value(),
        "MyTag"
    );
    assert!(GulfAddress::from_form(GulfRail::Aani, "alias", "x").is_err());
    // Fawran: alias is accepted exactly as entered (its
    // rules are per-bank; none is invented).
    assert_eq!(
        GulfAddress::from_form(GulfRail::Fawran, "alias", "ShopDoha-1")
            .expect("alias")
            .value(),
        "ShopDoha-1"
    );
    assert!(GulfAddress::from_form(GulfRail::Fawran, "tag", "x").is_err());
    // WAMD: mobile only; an IBAN form is refused in
    // words, because a Kuwaiti IBAN transfer is not WAMD.
    assert!(GulfAddress::from_form(GulfRail::Wamd, "mobile", "+96599112233").is_ok());
    let iban_err = GulfAddress::from_form(GulfRail::Wamd, "iban", "KW81CBKU0000000000001234560101")
        .expect_err("wamd has no iban form");
    assert!(iban_err.contains("mobile number only"), "{iban_err}");
    // sarie: the proxy forms.
    assert!(GulfAddress::from_form(GulfRail::Sarie, "national_id", "1098765432").is_ok());
    assert!(GulfAddress::from_form(GulfRail::Sarie, "unified_number", "7001234567").is_ok());
    assert!(GulfAddress::from_form(GulfRail::Sarie, "email", "shop@example.sa").is_ok());
    assert!(GulfAddress::from_form(GulfRail::Sarie, "email", "not-an-email").is_err());
    assert!(GulfAddress::from_form(GulfRail::Sarie, "alias", "x").is_err());
}

#[test]
fn iban_shapes_are_per_country_and_check_digits_enforced() {
    // AE IBAN, 23 characters (a published example shape).
    assert!(GulfAddress::from_form(GulfRail::Aani, "iban", "AE070331234567890123456").is_ok());
    assert!(GulfAddress::from_form(GulfRail::Aani, "iban", "AE070331234567890123457").is_err());
    // QA IBAN, 29 characters.
    assert!(
        GulfAddress::from_form(GulfRail::Fawran, "iban", "QA58DOHB00001234567890ABCDEFG").is_ok()
    );
    // SA IBAN, 24 characters.
    assert!(GulfAddress::from_form(GulfRail::Sarie, "iban", "SA0380000000608010167519").is_ok());
    assert!(GulfAddress::from_form(GulfRail::Sarie, "iban", "SA0380000000608010167518").is_err());
}

#[test]
fn bank_terms_gate_blocks_instructions_until_recorded() {
    let mut registration = aani_tag_registration();
    assert!(!registration.bank_terms_on_file());
    assert_eq!(registration.verification(), VerificationState::Unverified);
    let refused = registration.instruction_for("inv-g-1", "120.00", None);
    assert!(
        refused
            .expect_err("gate must refuse")
            .contains("not on file"),
        "gate message"
    );
    registration.record_bank_terms_on_file();
    assert!(registration.bank_terms_on_file());
    let instruction = registration
        .instruction_for("inv-g-1", "120.00", None)
        .expect("instruction after terms recorded");
    assert_eq!(instruction.rail, GulfRail::Aani);
    assert_eq!(instruction.address.value(), "shop.tag.001");
    assert_eq!(instruction.reference, "inv-g-1");
    assert_eq!(instruction.amount_text, "120.00");
}

#[test]
fn kwd_amounts_use_three_fraction_digits() {
    assert!(validate_amount_text_for("10.500", 3).is_ok());
    assert!(validate_amount_text_for("10.500", 2).is_err());
    assert_eq!(
        amount_text_to_minor_for("10.500", 3).expect("kwd minor"),
        10_500
    );
    assert_eq!(
        amount_text_to_minor_for("10.5", 3).expect("kwd minor"),
        10_500
    );
    assert_eq!(
        amount_text_to_minor_for("250.00", 2).expect("aed minor"),
        25_000
    );
    assert!(amount_text_to_minor_for("0.00", 2).is_err());
}

#[test]
fn registration_starts_unverified_and_selects_by_scope() {
    let operator = aani_tag_registration();
    let merchant_address =
        GulfAddress::from_form(GulfRail::Aani, "mobile", "+971501112233").expect("mobile");
    let merchant = GulfRegistration::register_scoped(
        GulfRail::Aani,
        merchant_address,
        "Shop Dubai",
        RailAccountScope::Merchant("tenant-7".to_string()),
    )
    .expect("merchant registration");
    let all = vec![operator, merchant];
    let picked = select_registration(&all, GulfRail::Aani, Some("tenant-7"))
        .expect("merchant account picked first");
    assert_eq!(picked.address().value(), "+971501112233");
    let picked = select_registration(&all, GulfRail::Aani, None).expect("operator fallback");
    assert_eq!(picked.address().value(), "shop.tag.001");
    // A different rail selects nothing from Aani accounts.
    assert!(select_registration(&all, GulfRail::Sarie, None).is_none());
}
