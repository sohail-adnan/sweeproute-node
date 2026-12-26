use super::*;

#[test]
fn caller_fee_overrides_are_ignored_and_project_terms_are_reused() {
    let request = json!({
        "projectId": Uuid::new_v4(),
        "chainId": 84532,
        "orderId": "caller-fees",
        "baseAmount": "50000000",
        "expiresMinutes": 60,
        "feePayerMode": "customer_pays",
        "flatFeeUsdMicros": 0,
        "platformFeeBps": 0,
        "operatorFeeBps": 0
    });
    let session_request: CreatePaymentReq =
        serde_json::from_value(request.clone()).expect("session invoice request");
    let api_key_request: ApiInvoiceReq =
        serde_json::from_value(request).expect("API-key invoice request");

    assert_eq!(session_request.expires_minutes, 60);
    assert_eq!(api_key_request.expires_minutes, 60);
    assert_eq!(session_request.base_amount, "50000000");
    assert_eq!(api_key_request.base_amount, "50000000");

    let configured_collector = parse_address("0x00000000000000000000000000000000000009E2").unwrap();
    let fees = resolve_invoice_fees("merchant_absorbs", 200, configured_collector)
        .expect("project fee terms");
    assert!(!fees.customer_pays);
    assert_eq!(fees.operator_fee_bps, 200);
    assert_eq!(fees.operator_collector, configured_collector);
    assert_eq!(fees.flat_fee_usd_micros, MAX_PLATFORM_FLAT_USD_MICROS);
    assert_eq!(fees.platform_fee_bps, MAX_PLATFORM_FEE_BPS);

    let split = quote_split(&SplitRequest {
        amount: 50_000_000,
        token_decimals: 6,
        flat_fee_usd_micros: fees.flat_fee_usd_micros,
        platform_fee_bps: fees.platform_fee_bps,
        operator_fee_bps: fees.operator_fee_bps,
        has_operator: fees.operator_collector != ZERO_ADDRESS,
        customer_pays: fees.customer_pays,
    })
    .expect("configured project fee quote");
    assert!(split.sweepable);
    assert_eq!(split.gross_amount, 50_000_000);
    assert!(split.platform_fee > 0);
    assert!(split.operator_fee > 0);

    let terms = DepositTerms {
        recipient: parse_address("0x0000000000000000000000000000000000000003").unwrap(),
        operator_collector: fees.operator_collector,
        order_id: [0; 32],
        token: parse_address("0x0000000000000000000000000000000000000004").unwrap(),
        expected_decimals: 6,
        flat_fee_usd_micros: fees.flat_fee_usd_micros,
        platform_fee_bps: fees.platform_fee_bps,
        operator_fee_bps: fees.operator_fee_bps,
        min_gross_amount: split.gross_amount,
    };
    assert_eq!(terms.operator_collector, configured_collector);
    assert_eq!(terms.flat_fee_usd_micros, MAX_PLATFORM_FLAT_USD_MICROS);
    assert_eq!(terms.platform_fee_bps, MAX_PLATFORM_FEE_BPS);
    assert_eq!(terms.operator_fee_bps, 200);
    assert_eq!(terms.min_gross_amount, split.gross_amount);

    assert!(resolve_invoice_fees("nobody_pays", 200, configured_collector).is_err());
}

#[test]
fn invoice_expiry_defaults_to_thirty_minutes() {
    let request: ApiInvoiceReq = serde_json::from_value(json!({
        "chainId": 84532,
        "orderId": "default-expiry",
        "baseAmount": "50000000"
    }))
    .expect("API-key invoice request");
    assert_eq!(request.expires_minutes, 30);
}
