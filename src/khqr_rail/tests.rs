//! KHQR tests. The four payload vectors are the golden
//! vectors from the programme research file
//! (`sweeproute-rails-build-20261230/research/
//! emvco-khqr-karekod.md` section 1.6), each CRC-verified
//! during that research against the NBC Guideline and the
//! official SDK's PHP port. They must match byte-for-byte.

use super::*;
use crate::emvco_rails::verify_crc;

fn base_payment() -> KhqrPayment {
    KhqrPayment {
        account_id: "test_bakong@devb".to_string(),
        kind: KhqrAccountKind::Individual,
        merchant_id: None,
        acquiring_bank: None,
        currency: KhqrCurrency::Khr,
        category_code: DEFAULT_CATEGORY_CODE.to_string(),
        merchant_name: "Lucky Supermarket".to_string(),
        merchant_city: "Phnom Penh".to_string(),
        amount_text: None,
        bill_number: None,
        mobile: None,
        store_label: None,
        terminal_label: None,
        purpose: None,
        created_ms: None,
        expires_ms: None,
    }
}

/// KH-1: static, tag 29, riel, from the NBC Guideline.
#[test]
fn kh1_static_individual_matches_guideline_vector() {
    let mut payment = base_payment();
    payment.created_ms = Some(1_633_921_024_778);
    let payload = build_khqr_payload(&payment).expect("KH-1 builds");
    assert_eq!(
        payload,
        "00020101021129200016test_bakong@devb5204599953031165802KH5917Lucky Supermarket6010Phnom Penh9917001316339210247786304102F"
    );
    assert!(verify_crc(&payload));
}

/// KH-2: dynamic, tag 29, riel, amount 1,000, from the NBC
/// Guideline. The Guideline renders the amount as a whole
/// number.
#[test]
fn kh2_dynamic_individual_matches_guideline_vector() {
    let mut payment = base_payment();
    payment.amount_text = Some("1000".to_string());
    payment.created_ms = Some(1_633_923_455_582);
    let payload = build_khqr_payload(&payment).expect("KH-2 builds");
    assert_eq!(
        payload,
        "00020101021229200016test_bakong@devb520459995303116540410005802KH5917Lucky Supermarket6010Phnom Penh9917001316339234555826304D1EB"
    );
    assert!(verify_crc(&payload));
}

/// KH-3: static, tag 30, corporate, from the PHP port of the
/// official SDK. No tag 99: no timestamps were supplied.
#[test]
fn kh3_static_corporate_matches_sdk_vector() {
    let mut payment = base_payment();
    payment.account_id = "jonhsmith@nbcq".to_string();
    payment.kind = KhqrAccountKind::Corporate;
    payment.merchant_id = Some("123456".to_string());
    payment.acquiring_bank = Some("Dev Bank".to_string());
    payment.merchant_name = "Jonh Smith".to_string();
    payment.merchant_city = "Siem Reap".to_string();
    payment.mobile = Some("85512345678".to_string());
    let payload = build_khqr_payload(&payment).expect("KH-3 builds");
    assert_eq!(
        payload,
        "00020101021130400014jonhsmith@nbcq01061234560208Dev Bank5204599953031165802KH5910Jonh Smith6009Siem Reap621502118551234567863048C75"
    );
    assert!(verify_crc(&payload));
}

/// KH-4: dynamic, tag 29, riel, amount in the SDK's float
/// rendering (`5000.0`), field 62 bill/store/terminal, from
/// the PHP port's decode example.
#[test]
fn kh4_dynamic_with_field_62_matches_sdk_vector() {
    let mut payment = base_payment();
    payment.account_id = "john_smith@devb".to_string();
    payment.merchant_name = "jonh smith".to_string();
    payment.amount_text = Some("5000.0".to_string());
    payment.bill_number = Some("#INV-2003".to_string());
    payment.store_label = Some("Coffee Klaing".to_string());
    payment.terminal_label = Some("#2".to_string());
    payment.created_ms = Some(1_613_027_972_757);
    let payload = build_khqr_payload(&payment).expect("KH-4 builds");
    assert_eq!(
        payload,
        "00020101021229190015john_smith@devb52045999530311654065000.05802KH5910jonh smith6010Phnom Penh62360109#INV-20030313Coffee Klaing0702#299170013161302797275763049ACF"
    );
    assert!(verify_crc(&payload));
}

/// A dynamic code with both timestamps carries tag 99 with
/// subtag 00 (creation) and subtag 01 (expiry), the current
/// SDK shape.
#[test]
fn dynamic_code_with_expiry_carries_both_timestamps() {
    let mut payment = base_payment();
    payment.amount_text = Some("2500".to_string());
    payment.created_ms = Some(1_700_000_000_000);
    payment.expires_ms = Some(1_700_000_000_000 + 1_800_000);
    let payload = build_khqr_payload(&payment).expect("builds");
    assert!(payload.contains("9934"), "tag 99 length 34: {payload}");
    assert!(payload.contains("00131700000000000"));
    assert!(payload.contains("01131700001800000"));
    assert!(verify_crc(&payload));
}

#[test]
fn expiry_without_creation_or_before_it_is_refused() {
    let mut payment = base_payment();
    payment.expires_ms = Some(1_700_000_000_000);
    assert_eq!(
        build_khqr_payload(&payment),
        Err(KhqrError::InvalidTimestamp)
    );
    payment.created_ms = Some(1_700_000_000_000);
    payment.expires_ms = Some(1_700_000_000_000);
    assert_eq!(
        build_khqr_payload(&payment),
        Err(KhqrError::InvalidTimestamp)
    );
}

#[test]
fn corporate_without_merchant_id_is_refused() {
    let mut payment = base_payment();
    payment.kind = KhqrAccountKind::Corporate;
    assert!(matches!(
        build_khqr_payload(&payment),
        Err(KhqrError::MerchantIdMismatch(_))
    ));
    assert!(KhqrRegistration::register_scoped(
        "shop@devb",
        KhqrAccountKind::Corporate,
        None,
        None,
        KhqrCurrency::Khr,
        RailAccountScope::Operator,
    )
    .is_err());
}

#[test]
fn individual_with_merchant_id_is_refused() {
    let mut payment = base_payment();
    payment.merchant_id = Some("123456".to_string());
    assert!(matches!(
        build_khqr_payload(&payment),
        Err(KhqrError::MerchantIdMismatch(_))
    ));
}

#[test]
fn bakong_id_shape_is_enforced() {
    for bad in [
        "",
        "noatsign",
        "two@@signs",
        "@devb",
        "name@",
        "has space@devb",
        "this_name_is_far_too_long_for_the_field@devb",
    ] {
        let mut payment = base_payment();
        payment.account_id = bad.to_string();
        assert!(
            matches!(
                build_khqr_payload(&payment),
                Err(KhqrError::InvalidAccountId(_))
            ),
            "account id {bad:?} must be refused"
        );
    }
}

#[test]
fn amount_text_is_validated() {
    for bad in ["", "0", "0.00", "-5", "1.234", "abc", "1,000", ".5"] {
        let mut payment = base_payment();
        payment.amount_text = Some(bad.to_string());
        assert_eq!(
            build_khqr_payload(&payment),
            Err(KhqrError::InvalidAmount),
            "amount {bad:?} must be refused"
        );
    }
    for good in ["1", "1000", "5000.0", "5000.25", "0.50"] {
        let mut payment = base_payment();
        payment.amount_text = Some(good.to_string());
        assert!(build_khqr_payload(&payment).is_ok(), "amount {good:?}");
    }
}

#[test]
fn amount_minor_rendering_is_one_rule() {
    assert_eq!(
        format_amount_minor(KhqrCurrency::Khr, 1000).unwrap(),
        "1000"
    );
    assert_eq!(
        format_amount_minor(KhqrCurrency::Usd, 500_000).unwrap(),
        "5000.00"
    );
    assert_eq!(format_amount_minor(KhqrCurrency::Usd, 50).unwrap(), "0.50");
    assert_eq!(
        format_amount_minor(KhqrCurrency::Khr, 0),
        Err(KhqrError::InvalidAmount)
    );
    assert_eq!(
        format_amount_minor(KhqrCurrency::Usd, -1),
        Err(KhqrError::InvalidAmount)
    );
}

#[test]
fn usd_code_uses_field_53_840() {
    let mut payment = base_payment();
    payment.currency = KhqrCurrency::Usd;
    payment.amount_text = Some(format_amount_minor(KhqrCurrency::Usd, 1234).unwrap());
    let payload = build_khqr_payload(&payment).expect("builds");
    assert!(payload.contains("5303840"));
    assert!(payload.contains("540512.34"));
    assert!(verify_crc(&payload));
}

#[test]
fn category_code_must_be_four_digits() {
    let mut payment = base_payment();
    payment.category_code = "599".to_string();
    assert_eq!(
        build_khqr_payload(&payment),
        Err(KhqrError::InvalidCategoryCode)
    );
    payment.category_code = "0000".to_string();
    assert!(build_khqr_payload(&payment).is_ok());
}

#[test]
fn registration_starts_unverified_and_selects_by_scope() {
    let mut operator = KhqrRegistration::register_scoped(
        "operator@devb",
        KhqrAccountKind::Individual,
        None,
        None,
        KhqrCurrency::Khr,
        RailAccountScope::Operator,
    )
    .unwrap();
    assert_eq!(operator.verification(), VerificationState::Unverified);
    operator.mark_verified_by_operator();
    assert_eq!(operator.verification(), VerificationState::Verified);
    let merchant = KhqrRegistration::register_scoped(
        "merchant@devb",
        KhqrAccountKind::Corporate,
        Some("998877"),
        Some("Dev Bank".to_string()).as_deref(),
        KhqrCurrency::Usd,
        RailAccountScope::Merchant("tenant-1".to_string()),
    )
    .unwrap();
    let all = vec![operator, merchant];
    let chosen = select_registration(&all, Some("tenant-1")).unwrap();
    assert_eq!(chosen.account_id(), "merchant@devb");
    let chosen = select_registration(&all, Some("tenant-2")).unwrap();
    assert_eq!(chosen.account_id(), "operator@devb");
    let chosen = select_registration(&all, None).unwrap();
    assert_eq!(chosen.account_id(), "operator@devb");
}

#[test]
fn wire_names_round_trip() {
    assert_eq!(
        KhqrAccountKind::from_wire("individual").unwrap(),
        KhqrAccountKind::Individual
    );
    assert_eq!(
        KhqrAccountKind::from_wire("corporate").unwrap(),
        KhqrAccountKind::Corporate
    );
    assert!(KhqrAccountKind::from_wire("business").is_err());
    assert_eq!(KhqrCurrency::from_wire("KHR").unwrap(), KhqrCurrency::Khr);
    assert_eq!(KhqrCurrency::from_wire("USD").unwrap(), KhqrCurrency::Usd);
    assert!(KhqrCurrency::from_wire("EUR").is_err());
    assert_eq!(KhqrCurrency::Khr.as_str(), "KHR");
    assert_eq!(KhqrAccountKind::Corporate.as_str(), "corporate");
}

#[test]
fn fee_label_never_calls_a_bank_product_free() {
    assert!(KHQR_FEE_REALITY.contains("KHQR: free"));
    assert!(KHQR_FEE_REALITY.contains("ABA Pay"));
    assert!(KHQR_FEE_REALITY.contains("not to KHQR"));
}
