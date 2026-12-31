//! Europe pack tests. PAY by square vectors are the five
//! published SBA test data models (via the pay-by-square package,
//! matched byte for byte by Odoo's l10n_sk suite); the ZBP
//! strings are the Polish Banking Association recommendation's own
//! worked examples; the UPN record is the ZBS programmer guide's
//! worked example, including its field 20 length total of 193.

use super::*;
use crate::sepa_rail::{OperatorAttestation, RailAccountScope, VerificationState};

fn spayd_payment() -> SpaydPayment {
    SpaydPayment {
        account_iban: "CZ9106000000000000000123".to_string(),
        bic: None,
        amount_text: "450.00".to_string(),
        currency: "CZK".to_string(),
        rf_reference: None,
        variable_symbol: Some("1234567890".to_string()),
        constant_symbol: None,
        specific_symbol: None,
        due_date: None,
        message: Some("PLATBA ZA ZBOZI".to_string()),
        recipient_name: None,
        instant: false,
    }
}

#[test]
fn spayd_matches_cba_example_with_crc32_field() {
    let payload = build_spayd_payload(&spayd_payment()).expect("build");
    // The canonical string per the CBA rule: header first, the
    // remaining fields sorted by key, CRC32 field excluded. The
    // payload is that string with the CRC32 field in sorted place.
    let canonical =
        "SPD*1.0*ACC:CZ9106000000000000000123*AM:450.00*CC:CZK*MSG:PLATBA ZA ZBOZI*X-VS:1234567890";
    let crc = crc32fast::hash(canonical.as_bytes());
    let expected = format!(
        "SPD*1.0*ACC:CZ9106000000000000000123*AM:450.00*CC:CZK*CRC32:{crc:08X}*MSG:PLATBA ZA ZBOZI*X-VS:1234567890"
    );
    assert_eq!(payload, expected);
}

#[test]
fn spayd_second_cba_example_shape() {
    let mut payment = spayd_payment();
    payment.account_iban = "CZ3301000000000002970297".to_string();
    payment.amount_text = "555.55".to_string();
    payment.rf_reference = Some("7004139146".to_string());
    payment.variable_symbol = Some("0987654321".to_string());
    payment.specific_symbol = Some("1234567890".to_string());
    payment.constant_symbol = Some("0558".to_string());
    payment.due_date = Some("20210430".to_string());
    payment.message = Some("PRISPEVEK NA NADACI".to_string());
    let payload = build_spayd_payload(&payment).expect("build");
    assert!(payload.starts_with("SPD*1.0*ACC:CZ3301000000000002970297*AM:555.55*CC:CZK*"));
    assert!(payload.contains("*DT:20210430*"));
    assert!(payload.contains("*RF:7004139146*"));
    assert!(payload.contains("*X-KS:0558*"));
    assert!(payload.contains("*X-SS:1234567890*"));
    assert!(payload.ends_with("*X-VS:0987654321"));
}

#[test]
fn spayd_refusals() {
    let mut payment = spayd_payment();
    payment.amount_text = "10000000.00".to_string();
    assert!(build_spayd_payload(&payment).is_err(), "amount cap");
    payment.amount_text = "450.00".to_string();
    payment.variable_symbol = Some("12345678901".to_string());
    assert!(build_spayd_payload(&payment).is_err(), "X-VS cap");
    payment.variable_symbol = None;
    payment.account_iban = "CZ9106000000000000000124".to_string();
    assert!(build_spayd_payload(&payment).is_err(), "IBAN check digits");
}

const SK_IBAN: &str = "SK7700000000000000000000";

fn pbs_payment() -> PayBySquarePayment {
    PayBySquarePayment {
        amount_text: "1.00".to_string(),
        currency: "EUR".to_string(),
        due_date: Some("20200705".to_string()),
        variable_symbol: None,
        constant_symbol: None,
        specific_symbol: None,
        originator_reference: None,
        note: None,
        iban: SK_IBAN.to_string(),
        bic: None,
        beneficiary_name: "Foo".to_string(),
        beneficiary_address1: None,
        beneficiary_address2: None,
    }
}

#[test]
fn paybysquare_five_published_vectors_byte_for_byte() {
    let vectors: [(&str, &str); 5] = [
        (
            "\t1\t1\t1.00\tEUR\t20200705\t\t\t\t\t\t1\tSK7700000000000000000000\t\t0\t0\t\t\t",
            "000440007S3VT0DFSETNDU5J8KF4EI1MT7B3BBH3P91D830QDBA6IRPF97451V4U11PHMI423IDK7VVU5P800",
        ),
        (
            "\t1\t1\t1.00\tEUR\t20200705\t\t\t\t\t\t1\tSK7700000000000000000000\tFIOZSKBAXXX\t0\t0\t\t\t",
            "0004Q000DS03UHKLF59M2IK7FUCM3SBUK5FM62CCKLR4QOKAJSBPPL4ND4R66LSI1K92GURM0FH5E3DASNBTNAKASV94PB5VVU1BRO00",
        ),
        (
            "\t1\t1\t1.00\tEUR\t20200705\t11\t22\t33\t\t\t1\tSK7700000000000000000000\t\t0\t0\t\t\t",
            "0004G000EIUCQ7TO82O7GRAEMT06773UPLKOEC76BV3NBBNP7HPVSSJHUNVFBD7G6DAAMTDL4B8ND4D06QCNS7PHMPBVVVROGU000",
        ),
        (
            "\t1\t1\t1.00\tEUR\t20200705\t11\t22\t33\t\t\t1\tSK7700000000000000000000\t\t0\t0\tFoo\t\t",
            "0004M0006MISSBD0SBV1135OEDE05KA7IM2GBI0U0M5LHD5LIEP7D9CJO6T8GQDFUKCL7TOEGN8TDOVAJ2GL85IOEA8OV3O1AQOFVU3JKS00",
        ),
        (
            "\t1\t1\t1.00\tEUR\t20200705\t11\t22\t33\t\tmoney\t1\tSK7700000000000000000000\tFIOZSKBAXXX\t0\t0\tFoo\taddress 1\taddress 2",
            "0006Q0006GO7VIPNP2PPLDV1MO04PTB6C4OSM4KU3JKSDNJLJ0GBAT9GTI9DD7MFQKGMLI4RD7996S1K78MKT8S0F46HK5TF6A6GP881BBMM66JVFMBBSM9KQRM2TN2VRABUV7KFD22BFFIVVTFKO000",
        ),
    ];
    for (i, (sequence, expected)) in vectors.iter().enumerate() {
        let got = paybysquare_encode(sequence).expect("encode");
        assert_eq!(&got, expected, "vector SK-{}", i + 1);
    }
}

#[test]
fn paybysquare_builder_reproduces_sk4_and_sk5() {
    let mut payment = pbs_payment();
    payment.variable_symbol = Some("11".to_string());
    payment.constant_symbol = Some("22".to_string());
    payment.specific_symbol = Some("33".to_string());
    let sk4 = build_paybysquare_payload(&payment).expect("build SK-4");
    assert_eq!(
        sk4,
        "0004M0006MISSBD0SBV1135OEDE05KA7IM2GBI0U0M5LHD5LIEP7D9CJO6T8GQDFUKCL7TOEGN8TDOVAJ2GL85IOEA8OV3O1AQOFVU3JKS00"
    );
    payment.bic = Some("FIOZSKBAXXX".to_string());
    payment.note = Some("money".to_string());
    payment.beneficiary_address1 = Some("address 1".to_string());
    payment.beneficiary_address2 = Some("address 2".to_string());
    let sk5 = build_paybysquare_payload(&payment).expect("build SK-5");
    assert_eq!(
        sk5,
        "0006Q0006GO7VIPNP2PPLDV1MO04PTB6C4OSM4KU3JKSDNJLJ0GBAT9GTI9DD7MFQKGMLI4RD7996S1K78MKT8S0F46HK5TF6A6GP881BBMM66JVFMBBSM9KQRM2TN2VRABUV7KFD22BFFIVVTFKO000"
    );
}

#[test]
fn paybysquare_refusals() {
    let mut payment = pbs_payment();
    payment.beneficiary_name = "  ".to_string();
    assert!(
        build_paybysquare_payload(&payment).is_err(),
        "name required in 1.2.0"
    );
    payment.beneficiary_name = "Foo".to_string();
    payment.variable_symbol = Some("11".to_string());
    payment.originator_reference = Some("REF".to_string());
    assert!(
        build_paybysquare_payload(&payment).is_err(),
        "symbols plus ORI refused"
    );
}

fn upn_payment() -> UpnPayment {
    UpnPayment {
        payer_name: Some("Janez Plačnik".to_string()),
        payer_street: Some("Skopušnikova ulica 2".to_string()),
        payer_city: Some("1000 Ljubljana".to_string()),
        amount_minor: Some(7557),
        purpose_code: "COST".to_string(),
        purpose_text: "Obveznosti za 11/2022".to_string(),
        deadline: Some("05.12.2022".to_string()),
        recipient_iban: "SI56192001234567892".to_string(),
        recipient_reference: "SI121234567890120".to_string(),
        recipient_name: "Prejemnik d.o.o.".to_string(),
        recipient_street: Some("Testna ulica 12".to_string()),
        recipient_city: Some("1333 Kraj".to_string()),
    }
}

#[test]
fn upn_matches_zbs_worked_example() {
    let record = build_upn_record(&upn_payment()).expect("build");
    let expected = "UPNQR\n\n\n\n\nJanez Plačnik\nSkopušnikova ulica 2\n1000 Ljubljana\n00000007557\n\n\nCOST\nObveznosti za 11/2022\n05.12.2022\nSI56192001234567892\nSI121234567890120\nPrejemnik d.o.o.\nTestna ulica 12\n1333 Kraj\n193\n";
    assert_eq!(record, expected);
}

#[test]
fn upn_refusals() {
    let mut payment = upn_payment();
    payment.purpose_text = "Cijena €100".to_string();
    assert!(
        build_upn_record(&payment).is_err(),
        "euro sign is not Latin-2"
    );
    payment.purpose_text = "Obveznosti".to_string();
    payment.recipient_reference = "XX123".to_string();
    assert!(build_upn_record(&payment).is_err(), "reference shape");
    payment.recipient_reference = "RF18539007547034".to_string();
    assert!(
        build_upn_record(&payment).is_ok(),
        "valid RF reference accepted"
    );
    payment.purpose_code = "cost".to_string();
    assert!(build_upn_record(&payment).is_err(), "purpose code shape");
}

fn zbp_payment() -> ZbpPayment {
    ZbpPayment {
        recipient_id: Some("1234567890".to_string()),
        account_nrb: "92124012340001567890123456".to_string(),
        amount_minor: Some(1200),
        recipient_name: "Odbiorca 1".to_string(),
        title: "FV 1234/34/2012".to_string(),
    }
}

#[test]
fn zbp_matches_recommendation_examples() {
    assert_eq!(
        build_zbp_payload(&zbp_payment()).expect("build"),
        "1234567890|PL|92124012340001567890123456|001200|Odbiorca 1|FV 1234/34/2012|||"
    );
    let mut manual = zbp_payment();
    manual.amount_minor = None;
    assert_eq!(
        build_zbp_payload(&manual).expect("build"),
        "1234567890|PL|92124012340001567890123456|000000|Odbiorca 1|FV 1234/34/2012|||"
    );
    let mut type2 = zbp_payment();
    type2.recipient_id = None;
    type2.title = "Przelew ekspress".to_string();
    assert_eq!(
        build_zbp_payload(&type2).expect("build"),
        "|PL|92124012340001567890123456|001200|Odbiorca 1|Przelew ekspress|||"
    );
}

#[test]
fn zbp_refusals() {
    let mut payment = zbp_payment();
    payment.title = "FV: 1234".to_string();
    assert!(
        build_zbp_payload(&payment).is_err(),
        "colon is not in the permitted set"
    );
    payment.title = "FV 1234".to_string();
    payment.amount_minor = Some(1_000_000);
    assert!(
        build_zbp_payload(&payment).is_err(),
        "six-digit amount field"
    );
    payment.amount_minor = Some(1200);
    payment.recipient_name = "Bardzo długi odbiorca płatności".to_string();
    assert!(build_zbp_payload(&payment).is_err(), "name cap");
}

#[test]
fn amount_minor_conversion_is_exact() {
    assert_eq!(amount_text_to_minor_for("450.00", 2).expect("ok"), 45_000);
    assert_eq!(amount_text_to_minor_for("0.01", 2).expect("ok"), 1);
    assert_eq!(amount_text_to_minor_for("7", 2).expect("ok"), 700);
    assert!(amount_text_to_minor_for("1.005", 2).is_err());
    assert!(amount_text_to_minor_for("0", 2).is_err());
}

#[test]
fn registrations_select_by_scope_and_build() {
    let operator = EuropeRegistration::Zbp(
        ZbpRegistration::register_scoped(
            None,
            "92124012340001567890123456",
            "Operator Shop",
            RailAccountScope::Operator,
        )
        .expect("operator registration"),
    );
    let merchant = EuropeRegistration::Zbp(
        ZbpRegistration::register_scoped(
            None,
            "61109010140000071219812874",
            "Merchant Shop",
            RailAccountScope::Merchant("m-1".to_string()),
        )
        .expect("merchant registration"),
    );
    assert_eq!(operator.verification(), VerificationState::Unverified);
    let all = vec![operator, merchant];
    let chosen = select_registration(&all, Some("m-1")).expect("merchant chosen");
    assert_eq!(chosen.kind(), EuropeRailKind::Zbp);
    let payload = chosen
        .payload_for(Some("12.00"), "FV 1/2026")
        .expect("payload");
    assert_eq!(
        payload,
        "|PL|61109010140000071219812874|001200|Merchant Shop|FV 1/2026|||"
    );
    let chosen = select_registration(&all, Some("other")).expect("operator fallback");
    assert_eq!(chosen.scope(), &RailAccountScope::Operator);
    let mut verified = chosen.clone();
    verified.mark_verified_by_operator();
    assert_eq!(verified.verification(), VerificationState::Verified);
}

#[test]
fn fee_labels_are_honest() {
    for kind in [
        EuropeRailKind::Spayd,
        EuropeRailKind::PayBySquare,
        EuropeRailKind::Upn,
        EuropeRailKind::Zbp,
    ] {
        let label = fee_reality(kind);
        assert!(label.contains("free at scheme level"), "{label}");
        assert!(label.contains("bank tariff"), "{label}");
    }
    assert!(ZBP_FEE_REALITY.contains("BLIK is a separate paid"));
}

#[test]
fn rail_amount_text_minus_and_zero_rejected() {
    for bad in ["-1.00", "0", "0.00", "000"] {
        assert!(
            validate_amount_text_for(bad, 2).is_err(),
            "expected {bad:?} to be rejected"
        );
    }
    assert!(validate_amount_text_for("0.01", 2).is_ok());
}
