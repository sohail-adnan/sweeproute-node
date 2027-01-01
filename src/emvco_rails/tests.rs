use super::*;
use super::*;

fn payment(rail: EmvcoRail) -> EmvcoPayment {
    EmvcoPayment {
        rail,
        account_id: match rail {
            EmvcoRail::PromptPay => "0066812345678".to_string(),
            EmvcoRail::VietQr => "1234567890".to_string(),
            EmvcoRail::PayNow => "200012345X".to_string(),
            _ => "MERCHANT-001".to_string(),
        },
        bank_bin: (rail == EmvcoRail::VietQr).then(|| "970436".to_string()),
        merchant_name: "SweepRoute Op".to_string(),
        merchant_city: "Bangkok".to_string(),
        amount_minor: Some(10_000),
        reference: "INV20260042".to_string(),
    }
}

#[test]
fn crc16_matches_the_standard_check_value() {
    // CRC-16/CCITT-FALSE (the EMVCo checksum variant) has
    // the published check value 0x29B1 for "123456789".
    assert_eq!(crc16_ccitt(b"123456789"), 0x29B1);
}

#[test]
fn every_rail_builds_a_crc_valid_payload() {
    for rail in EmvcoRail::all() {
        let payload = build_payload(&payment(rail)).expect("payload");
        assert!(verify_crc(&payload), "{} payload CRC", rail.as_str());
        assert!(payload.starts_with("000201010212"), "{}", rail.as_str());
        assert!(
            payload.contains(rail.currency_numeric()),
            "{}",
            rail.as_str()
        );
    }
}

#[test]
fn promptpay_proxy_shapes_and_rejections() {
    let mut p = payment(EmvcoRail::PromptPay);
    p.account_id = "1234567890123".to_string();
    assert!(build_payload(&p).is_ok());
    p.account_id = "12345".to_string();
    assert!(build_payload(&p).is_err());
    let mut v = payment(EmvcoRail::VietQr);
    v.bank_bin = None;
    assert!(build_payload(&v).is_err());
}

#[test]
fn fee_labels_never_call_paid_rails_free() {
    for rail in [EmvcoRail::DuitNow, EmvcoRail::QrPh, EmvcoRail::Qris] {
        assert!(
            rail.fee_reality().contains("NOT free"),
            "{} label must state NOT free",
            rail.as_str()
        );
    }
    assert!(EmvcoRail::Qris.fee_reality().contains("0.7%"));
    assert!(EmvcoRail::DuitNow.fee_reality().contains("0.35%"));
    assert!(EmvcoRail::QrPh.fee_reality().contains("1.34%"));
    assert!(EmvcoRail::PayNow.fee_reality().contains("31 December 2028"));
}

#[test]
fn qris_static_to_dynamic_sets_amount_reference_and_crc() {
    let mut p = payment(EmvcoRail::Qris);
    p.amount_minor = None;
    let static_payload = build_payload(&p).expect("static");
    assert!(static_payload.contains("010211"));
    let dynamic = qris_static_to_dynamic(&static_payload, 25_000, "INV9").expect("dynamic");
    assert!(verify_crc(&dynamic));
    assert!(dynamic.contains("010212"));
    assert!(dynamic.contains("5406250.00"));
    assert!(dynamic.contains("INV9"));
    assert!(qris_static_to_dynamic("not-a-payload", 100, "INV9").is_err());
}

#[test]
fn claim_never_confirms_and_operator_confirmation_is_labelled() {
    let mut state = RailPaymentState::Awaiting;
    assert_eq!(state.source_label(), None);
    state.submit_payer_reference("SLIP-123").expect("claim");
    assert_eq!(state.as_str(), "claimed");
    assert_eq!(
        state.source_label(),
        Some("payer-submitted reference (claim, not proof)")
    );
    state.confirm_by_operator().expect("confirm");
    assert_eq!(state.as_str(), "confirmed");
    assert_eq!(
        state.source_label(),
        Some("operator confirmation (operator's own bank app)")
    );
    assert!(state.confirm_by_operator().is_err());
    assert!(state.submit_payer_reference("X").is_err());
}

#[test]
fn merchant_registration_wins_over_operator_for_an_invoice() {
    let operator = EmvcoRegistration::register_scoped(
        EmvcoRail::Qris,
        "OPERATOR-NMID",
        RailAccountScope::Operator,
    )
    .expect("operator");
    let merchant = EmvcoRegistration::register_scoped(
        EmvcoRail::Qris,
        "MERCHANT-NMID",
        RailAccountScope::Merchant("tenant-7".to_string()),
    )
    .expect("merchant");
    let all = [operator, merchant];
    let chosen = select_registration(&all, EmvcoRail::Qris, Some("tenant-7")).expect("chosen");
    assert_eq!(chosen.account_id(), "MERCHANT-NMID");
    assert_eq!(chosen.scope().as_str(), "merchant");
    let fallback = select_registration(&all, EmvcoRail::Qris, Some("tenant-9")).expect("fallback");
    assert_eq!(fallback.account_id(), "OPERATOR-NMID");
    assert_eq!(fallback.scope().as_str(), "operator");
}

#[test]
fn registration_starts_unverified() {
    let mut registration =
        EmvcoRegistration::register_scoped(EmvcoRail::DuitNow, "MID-1", RailAccountScope::Operator)
            .expect("register");
    assert_eq!(registration.verification().as_str(), "unverified");
    registration.mark_verified_by_operator();
    assert_eq!(registration.verification().as_str(), "verified");
    assert!(
        EmvcoRegistration::register_scoped(EmvcoRail::Qris, " ", RailAccountScope::Operator)
            .is_err()
    );
}

#[test]
fn fee_owed_parks_and_confirms_from_parked_only_after_the_gate() {
    // The Family B fee gate's state discipline: a claimed
    // payment parks in `fee_owed` (keeping its payer
    // reference, carrying no confirmation label), parking
    // twice reports no second transition, and confirmation
    // from `fee_owed` is the retry road the gate calls once
    // its pull stands recorded.
    let mut state = RailPaymentState::Awaiting;
    state.submit_payer_reference("SLIP-9").expect("claim");
    assert_eq!(state.park_fee_owed(), Ok(true));
    assert_eq!(state.as_str(), "fee_owed");
    assert_eq!(state.source_label(), None);
    assert_eq!(state.park_fee_owed(), Ok(false));
    state
        .confirm_by_account_owner(Some("tenant-7".to_string()))
        .expect("confirm from fee_owed");
    assert_eq!(state.as_str(), "confirmed");
    match &state {
        RailPaymentState::Confirmed {
            payer_reference,
            merchant_id,
            ..
        } => {
            assert_eq!(payer_reference.as_deref(), Some("SLIP-9"));
            assert_eq!(merchant_id.as_deref(), Some("tenant-7"));
        }
        other => panic!("expected confirmed, got {other:?}"),
    }
    // A confirmed payment can never be parked.
    assert!(state.park_fee_owed().is_err());
}
