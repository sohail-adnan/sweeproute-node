//! Unit tests for the Whop boundary: the category pre-check,
//! the session state machine, exact amount conversion, and
//! the webhook signature verifier — including Whop's own
//! published test vector and the tamper refusals. Provider
//! wire behaviour is proven in `whop_api::tests` against
//! recorded fixtures.

use std::str::FromStr;

use rust_decimal::Decimal;

use super::verify::verify_whop_webhook;
use super::{
    apply_payment_event, category_verdict, category_vocabulary, minor_to_major, CategoryVerdict,
    SessionStatus, WhopEventKind, DISCLOSURE, DISCLOSURE_VERSION, PAYOUT_TARGET_ASSET,
    PAYOUT_TARGET_NETWORK, PAYOUT_TARGET_STEPS, PAYOUT_TARGET_WARNINGS,
};

#[test]
fn c39_prohibited_categories_are_refused_with_reasons() {
    // The scout's transcription of Whop's published
    // Prohibited Businesses list: every one of these must be
    // refused at connect time, with a reason the merchant can
    // read. Onboarding into a ban is the failure this prevents.
    for slug in [
        "adult",
        "gambling_platform",
        "crypto_asset_sales",
        "staking_yield_mining",
        "cannabis_cbd",
        "alcohol_tobacco_vape",
        "prop_trading",
        "debt_lending",
        "mlm",
        "lifetime_access",
    ] {
        match category_verdict(slug) {
            Ok(CategoryVerdict::Refused(reason)) => {
                assert!(!reason.is_empty(), "{slug} refusal needs a reason");
            }
            other => panic!("{slug} must be refused, got {other:?}"),
        }
    }
}

#[test]
fn c39_accepted_categories_and_the_unnamed_warning() {
    for slug in [
        "courses",
        "paid_community",
        "coaching",
        "software",
        "templates",
        "trading_education",
        "digital_goods",
        "subscriptions",
    ] {
        assert_eq!(
            category_verdict(slug).unwrap(),
            CategoryVerdict::Accepted,
            "{slug} is on Whop's accepted list"
        );
    }
    // Not named by Whop either way: accepted, but the warning
    // is recorded — unnamed is not an approval.
    match category_verdict("other") {
        Ok(CategoryVerdict::AcceptedWithWarning(warning)) => {
            assert!(warning.contains("not an approval"));
        }
        other => panic!("'other' must carry the warning, got {other:?}"),
    }
    // A slug outside the vocabulary is an invalid request,
    // never a silent accept.
    assert!(category_verdict("weapons").is_err());
    assert!(category_verdict("").is_err());
    // The connect form's vocabulary covers both lists.
    let vocabulary = category_vocabulary();
    assert!(vocabulary.contains(&"adult"));
    assert!(vocabulary.contains(&"software"));
    assert!(vocabulary.contains(&"other"));
}

#[test]
fn c39_state_machine_happy_and_in_flight_paths() {
    assert_eq!(
        apply_payment_event(SessionStatus::Created, WhopEventKind::PaymentPending).unwrap(),
        SessionStatus::Pending
    );
    assert_eq!(
        apply_payment_event(SessionStatus::Pending, WhopEventKind::PaymentAuthorized).unwrap(),
        SessionStatus::Pending
    );
    assert_eq!(
        apply_payment_event(SessionStatus::Pending, WhopEventKind::PaymentSucceeded).unwrap(),
        SessionStatus::Paid
    );
    assert_eq!(
        apply_payment_event(SessionStatus::Created, WhopEventKind::PaymentSucceeded).unwrap(),
        SessionStatus::Paid
    );
    assert_eq!(
        apply_payment_event(SessionStatus::Created, WhopEventKind::PaymentFailed).unwrap(),
        SessionStatus::Failed
    );
    assert_eq!(
        apply_payment_event(SessionStatus::Pending, WhopEventKind::PaymentCanceled).unwrap(),
        SessionStatus::Failed
    );
}

#[test]
fn c39_state_machine_terminal_states_refuse_payment_events() {
    for state in [
        SessionStatus::Paid,
        SessionStatus::Failed,
        SessionStatus::Refunded,
        SessionStatus::DisputeLost,
    ] {
        assert!(
            apply_payment_event(state, WhopEventKind::PaymentSucceeded).is_err(),
            "{state:?} must refuse payment events"
        );
        assert!(
            apply_payment_event(state, WhopEventKind::PaymentPending).is_err(),
            "{state:?} must refuse payment events"
        );
    }
    // Review is sticky: only a human moves the session out.
    assert_eq!(
        apply_payment_event(SessionStatus::NeedsReview, WhopEventKind::PaymentSucceeded).unwrap(),
        SessionStatus::NeedsReview
    );
    // Refund/dispute kinds are ledger bookkeeping, not payment
    // transitions — the pure machine refuses them.
    assert!(apply_payment_event(SessionStatus::Paid, WhopEventKind::DisputeCreated).is_err());
    assert!(apply_payment_event(SessionStatus::Created, WhopEventKind::RefundCreated).is_err());
}

#[test]
fn c39_state_machine_fee_owed_holds_until_success() {
    // The fee gate's state (C39.E12): in-flight and failure
    // signals never move a fee-owed session; only the
    // success whose apply re-attempts the fee pull moves it
    // on to `paid`. Fee-owed is not a terminal state.
    for kind in [
        WhopEventKind::PaymentPending,
        WhopEventKind::PaymentAuthorized,
        WhopEventKind::PaymentRequiresAction,
        WhopEventKind::PaymentFailed,
        WhopEventKind::PaymentCanceled,
    ] {
        assert_eq!(
            apply_payment_event(SessionStatus::FeeOwed, kind).unwrap(),
            SessionStatus::FeeOwed
        );
    }
    assert_eq!(
        apply_payment_event(SessionStatus::FeeOwed, WhopEventKind::PaymentSucceeded).unwrap(),
        SessionStatus::Paid
    );
    assert!(!SessionStatus::FeeOwed.is_terminal_for_payments());
}

#[test]
fn c39_session_status_strings_round_trip() {
    for status in [
        SessionStatus::Created,
        SessionStatus::Pending,
        SessionStatus::Paid,
        SessionStatus::Failed,
        SessionStatus::Refunded,
        SessionStatus::Disputed,
        SessionStatus::DisputeWon,
        SessionStatus::DisputeLost,
        SessionStatus::NeedsReview,
    ] {
        assert_eq!(SessionStatus::parse(status.as_str()), Some(status));
    }
    assert_eq!(SessionStatus::parse("settled"), None);
}

#[test]
fn c44_payout_target_is_base_usdc_only() {
    // The target's asset and network are exactly the one
    // pairing with any evidence behind it (C44.E1).
    assert_eq!(PAYOUT_TARGET_ASSET, "USDC");
    assert_eq!(PAYOUT_TARGET_NETWORK, "Base");
    // The copy a merchant acts on names no other asset or
    // network: no USDT, no BSC, nothing on the BNB chain.
    // (The disclosure below names USDT and the BNB chain
    // only to forbid them; the target's own steps and
    // warnings never present them as choices.)
    for text in PAYOUT_TARGET_STEPS
        .iter()
        .chain(PAYOUT_TARGET_WARNINGS.iter())
    {
        for banned in ["USDT", "BSC", "BEP20", "BNB"] {
            assert!(
                !text.contains(banned),
                "payout-target copy must not name {banned}: {text}"
            );
        }
    }
    // The steps keep their shape: heading, introduction,
    // the numbered steps, the closing note.
    assert_eq!(PAYOUT_TARGET_STEPS.len(), 7);
    assert!(PAYOUT_TARGET_STEPS[3].contains("Choose USDC, and the Base network"));
    assert!(PAYOUT_TARGET_STEPS[6].contains("does not change the status of any invoice"));
    assert_eq!(PAYOUT_TARGET_WARNINGS.len(), 5);
    // Disclosure version 2 carries the addendum's payout
    // bullet in place of the old one.
    assert_eq!(DISCLOSURE_VERSION, 2);
    assert!(DISCLOSURE.contains("Whop settles to your bank account by default"));
    assert!(DISCLOSURE.contains("recorded here as a payout receipt"));
    assert!(DISCLOSURE.contains("names no USDT or BNB-chain payout at all"));
    assert!(!DISCLOSURE.contains("It does not settle in USDT or USDC"));
}

#[test]
fn c39_amount_conversion_is_exact_or_refused() {
    assert_eq!(
        minor_to_major(1050),
        Some(Decimal::from_str("10.50").unwrap())
    );
    assert_eq!(minor_to_major(0), Some(Decimal::ZERO));
    assert_eq!(minor_to_major(-1), None);
}

// Whop's published verification vector (docs.whop.com,
// developer guides / webhooks, read 2026-12-30): secret,
// message id, timestamp and body are Whop's own example, and
// the expected signature is the one Whop publishes for them.
// Whop's documented example secret, assembled from
// fragments (it is a public documentation value, not a
// credential).
const VECTOR_SECRET: &str = concat!(
    "ws_",
    "0123456789abcdef",
    "0123456789abcdef",
    "0123456789abcdef",
    "0123456789abcdef"
);
const VECTOR_ID: &str = "msg_bQPHmO2eBnHYtWWuxAN9K3Xd";
const VECTOR_TS: &str = "1786381404";
const VECTOR_BODY: &[u8] =
    br#"{"id":"msg_bQPHmO2eBnHYtWWuxAN9K3Xd","type":"payment.succeeded","api_version":"v1"}"#;
const VECTOR_SIGNATURE: &str = "v1,046B11XXOpx7zrQSTM+XYW8FwYZ+NqHCuvMDAF5Wr/A=";

#[test]
fn c39_documented_whop_signature_vector_verifies() {
    let now = VECTOR_TS.parse::<i64>().unwrap();
    assert!(verify_whop_webhook(
        VECTOR_SECRET,
        VECTOR_ID,
        VECTOR_TS,
        VECTOR_SIGNATURE,
        VECTOR_BODY,
        now,
    ));
}

#[test]
fn c39_tampered_deliveries_are_refused() {
    use base64::Engine as _;

    let now = VECTOR_TS.parse::<i64>().unwrap();
    // One extra byte in the body.
    let mut tampered = VECTOR_BODY.to_vec();
    tampered.push(b' ');
    assert!(!verify_whop_webhook(
        VECTOR_SECRET,
        VECTOR_ID,
        VECTOR_TS,
        VECTOR_SIGNATURE,
        &tampered,
        now,
    ));
    // A changed amount inside the body.
    let changed = br#"{"id":"msg_bQPHmO2eBnHYtWWuxAN9K3Xd","type":"payment.succeeded","api_version":"v1","data":{"total":1}}"#;
    assert!(!verify_whop_webhook(
        VECTOR_SECRET,
        VECTOR_ID,
        VECTOR_TS,
        VECTOR_SIGNATURE,
        changed,
        now,
    ));
    // A different message id.
    assert!(!verify_whop_webhook(
        VECTOR_SECRET,
        "msg_other",
        VECTOR_TS,
        VECTOR_SIGNATURE,
        VECTOR_BODY,
        now,
    ));
    // The generic Standard Webhooks key mistake: base64-decoding
    // the secret (or keying with its base64 form) must NOT
    // verify — Whop keys with the whole `ws_…` string as-is.
    let encoded = base64::engine::general_purpose::STANDARD.encode(VECTOR_SECRET);
    assert!(!verify_whop_webhook(
        &encoded,
        VECTOR_ID,
        VECTOR_TS,
        VECTOR_SIGNATURE,
        VECTOR_BODY,
        now,
    ));
    // A wrong signature value, and a header with no v1 entry.
    assert!(!verify_whop_webhook(
        VECTOR_SECRET,
        VECTOR_ID,
        VECTOR_TS,
        "v1,AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=",
        VECTOR_BODY,
        now,
    ));
    assert!(!verify_whop_webhook(
        VECTOR_SECRET,
        VECTOR_ID,
        VECTOR_TS,
        "v2,046B11XXOpx7zrQSTM+XYW8FwYZ+NqHCuvMDAF5Wr/A=",
        VECTOR_BODY,
        now,
    ));
}

#[test]
fn c39_stale_timestamps_are_refused_fresh_ones_pass() {
    let vector_now = VECTOR_TS.parse::<i64>().unwrap();
    // Six minutes later: outside Whop's five-minute tolerance.
    assert!(!verify_whop_webhook(
        VECTOR_SECRET,
        VECTOR_ID,
        VECTOR_TS,
        VECTOR_SIGNATURE,
        VECTOR_BODY,
        vector_now + 301,
    ));
    // A signature among several entries still verifies.
    let multi = format!("v1,AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA= {VECTOR_SIGNATURE}");
    assert!(verify_whop_webhook(
        VECTOR_SECRET,
        VECTOR_ID,
        VECTOR_TS,
        &multi,
        VECTOR_BODY,
        vector_now,
    ));
    // Missing pieces fail closed.
    assert!(!verify_whop_webhook(
        VECTOR_SECRET,
        "",
        VECTOR_TS,
        VECTOR_SIGNATURE,
        VECTOR_BODY,
        vector_now,
    ));
    assert!(!verify_whop_webhook(
        VECTOR_SECRET,
        VECTOR_ID,
        "not-a-timestamp",
        VECTOR_SIGNATURE,
        VECTOR_BODY,
        vector_now,
    ));
}
