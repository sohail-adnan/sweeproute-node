//! Tests for the x402 protocol boundary.

use super::{
    decode_payment_header, encode_payment_header, ExactPaymentBody, PaymentPayload,
    PaymentRequiredChallenge, PaymentRequirements, TransferAuthorization, X402Error,
};

const ASSET: &str = "0x036CbD53842c5426634e7929541eC2318f3dCF7e";
const PAY_TO: &str = "0x209693Bc6afc0C5328bA36FaF03C514EF312287C";
const PAYER: &str = "0x857b06519E91e3A54538791bDbb0E22373e36b66";

fn requirements() -> PaymentRequirements {
    PaymentRequirements {
        scheme: "exact".to_string(),
        network: "base-sepolia".to_string(),
        asset: ASSET.to_string(),
        pay_to: PAY_TO.to_string(),
        max_amount_required: "10000".to_string(),
        resource: "https://node.example.com/report".to_string(),
        max_timeout_seconds: 60,
    }
}

fn payload() -> PaymentPayload {
    PaymentPayload {
        x402_version: 1,
        scheme: "exact".to_string(),
        network: "base-sepolia".to_string(),
        payload: ExactPaymentBody {
            signature: "0xdeadbeef".to_string(),
            authorization: TransferAuthorization {
                from: PAYER.to_string(),
                to: PAY_TO.to_string(),
                value: "10000".to_string(),
                valid_after: "1700000000".to_string(),
                valid_before: "1700003600".to_string(),
                nonce: "f4186d0f6c0e4b1d8f3a2b1c0d9e8f70".to_string(),
            },
        },
    }
}

#[test]
fn challenge_round_trips_through_json() {
    let challenge =
        PaymentRequiredChallenge::new(vec![requirements()], None).expect("challenge must validate");
    let json = challenge.to_json().expect("challenge must render");
    assert!(json.contains("\"x402Version\":1"));
    assert!(json.contains("\"maxAmountRequired\":\"10000\""));
    assert!(json.contains("\"payTo\""));
    let parsed = PaymentRequiredChallenge::from_json(&json).expect("challenge must parse");
    assert_eq!(parsed, challenge);
}

#[test]
fn challenge_refuses_empty_options_bad_scheme_and_zero_amount() {
    assert_eq!(
        PaymentRequiredChallenge::new(vec![], None),
        Err(X402Error::NoPaymentOptions)
    );
    let mut bad_scheme = requirements();
    bad_scheme.scheme = "deferred".to_string();
    assert!(matches!(
        PaymentRequiredChallenge::new(vec![bad_scheme], None),
        Err(X402Error::UnsupportedScheme(_))
    ));
    let mut zero_amount = requirements();
    zero_amount.max_amount_required = "0".to_string();
    assert!(matches!(
        PaymentRequiredChallenge::new(vec![zero_amount], None),
        Err(X402Error::BadAmount(_))
    ));
    let mut bad_asset = requirements();
    bad_asset.asset = "not-an-address".to_string();
    assert_eq!(
        PaymentRequiredChallenge::new(vec![bad_asset], None),
        Err(X402Error::BadAddress)
    );
}

#[test]
fn payment_header_round_trips_through_base64() {
    let original = payload();
    let header = encode_payment_header(&original).expect("payload must encode");
    let decoded = decode_payment_header(&header).expect("header must decode");
    assert_eq!(decoded, original);
}

#[test]
fn payment_header_refuses_garbage_and_bad_windows() {
    assert!(matches!(
        decode_payment_header("!!! not base64 !!!"),
        Err(X402Error::BadBase64(_))
    ));
    assert!(matches!(
        decode_payment_header("aGVsbG8="),
        Err(X402Error::BadJson(_))
    ));
    let mut closed_window = payload();
    closed_window.payload.authorization.valid_before = "1700000000".to_string();
    assert_eq!(
        encode_payment_header(&closed_window),
        Err(X402Error::BadValidityWindow)
    );
    let mut wrong_version = payload();
    wrong_version.x402_version = 2;
    assert_eq!(
        encode_payment_header(&wrong_version),
        Err(X402Error::UnsupportedVersion(2))
    );
}
