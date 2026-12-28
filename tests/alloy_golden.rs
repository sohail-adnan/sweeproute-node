//! Golden-vector consumption proofs for `sweeproute-core` (CONTRACTS.md
//! C12/C21). File and test names are preserved from the pre-core Alloy
//! crate so clause mappings do not move; the vectors now prove the node
//! consumes the shared core at the pinned rev. Salt and calldata are
//! byte-identical to the pre-core implementation; the deposit address is
//! the contracts golden vector under the final core init-code hash pin
//! (C21.E5, superseding the stale pre-core pin and PR #124).

use sweeproute_core::constants::{BASE_MAINNET_USDC, VERIFIED_INIT_CODE_HASH};
use sweeproute_core::evm::{
    DepositTerms, SweepItem, ZERO_ADDRESS, derive_deposit_address, derive_invoice_order_id,
    encode_sweep_many_calldata, format_bytes32, format_eip55, normalize_order_id, parse_address,
    parse_bytes32, validate_sweep_batch,
};
use sweeproute_core::fees::{SplitRequest, ceil_bps_fee, quote_split};

fn golden_terms() -> DepositTerms {
    DepositTerms {
        recipient: parse_address("0x000000000000000000000000000000000000A001").unwrap(),
        operator_collector: parse_address("0x00000000000000000000000000000000000009E2").unwrap(),
        order_id: normalize_order_id("golden-order-1").unwrap(),
        token: parse_address("0xa0Cb889707d426A7A386870A03bc70d1b0697598").unwrap(),
        expected_decimals: 6,
        flat_fee_usd_micros: 1_000_000,
        platform_fee_bps: 100,
        operator_fee_bps: 200,
        min_gross_amount: 50_000_000,
    }
}

fn quote(
    amount: u128,
    flat: u32,
    platform_bps: u16,
    operator_bps: u16,
    customer_pays: bool,
) -> sweeproute_core::fees::SplitQuote {
    quote_split(&SplitRequest {
        amount,
        token_decimals: 6,
        flat_fee_usd_micros: flat,
        platform_fee_bps: platform_bps,
        operator_fee_bps: operator_bps,
        has_operator: operator_bps != 0,
        customer_pays,
    })
    .unwrap()
}

#[test]
fn alloy_create2_golden_vector_identical() {
    let factory = parse_address("0x1d1499e622D69689cdf9004d05Ec547d650Ff211").unwrap();
    assert_eq!(
        VERIFIED_INIT_CODE_HASH,
        "0x546f5b5cfb1555857b797e65f501e94e08a7437872a57de88f7156b3673493f2"
    );
    let init_hash = parse_bytes32(VERIFIED_INIT_CODE_HASH).unwrap();
    let (salt, dep) = derive_deposit_address(8453, &factory, &init_hash, &golden_terms());
    assert_eq!(
        format_bytes32(&salt),
        "0x545cb0d85983f3ccbbac5736bf40fd8b61c46400a8399acedcb56044105cdfa5"
    );
    // Final-pin golden deposit (contracts); the stale-pin deposit differs.
    assert_eq!(
        format_eip55(&dep),
        "0xd236E1DC5e7Af453357ba92711b7f58C319b909E"
    );
    assert_eq!(
        format_bytes32(&normalize_order_id("golden-order-1").unwrap()),
        "0xf6abcee61f40318133e4923c1b9779e013fcc05f3b827ed187b2989b744ec146"
    );
}

#[test]
fn golden_vector_matches_solidity_byte_for_byte() {
    // Same vector as alloy_create2_golden_vector_identical; this name is the
    // pre-existing C2.E1 contract proof and must keep mapping after the move
    // to the shared core.
    let factory = parse_address("0x1d1499e622D69689cdf9004d05Ec547d650Ff211").unwrap();
    let init_hash = parse_bytes32(VERIFIED_INIT_CODE_HASH).unwrap();
    let (salt, dep) = derive_deposit_address(8453, &factory, &init_hash, &golden_terms());
    assert_eq!(
        format_bytes32(&salt),
        "0x545cb0d85983f3ccbbac5736bf40fd8b61c46400a8399acedcb56044105cdfa5"
    );
    assert_eq!(
        format_eip55(&dep),
        "0xd236E1DC5e7Af453357ba92711b7f58C319b909E"
    );
}

#[test]
fn alloy_sweep_many_calldata_golden_identical() {
    let item = SweepItem {
        terms: golden_terms(),
        min_net_amount: 48_500_000,
    };
    let calldata = encode_sweep_many_calldata(&[item]);
    assert!(
        calldata.starts_with("0xde7b4662"),
        "selector from core sweepMany signature"
    );
    assert_eq!(
        calldata,
        "0xde7b466200000000000000000000000000000000000000000000000000000000000000200000000000000000000000000000000000000000000000000000000000000001000000000000000000000000000000000000000000000000000000000000a00100000000000000000000000000000000000000000000000000000000000009e2f6abcee61f40318133e4923c1b9779e013fcc05f3b827ed187b2989b744ec146000000000000000000000000a0cb889707d426a7a386870a03bc70d1b0697598000000000000000000000000000000000000000000000000000000000000000600000000000000000000000000000000000000000000000000000000000f4240000000000000000000000000000000000000000000000000000000000000006400000000000000000000000000000000000000000000000000000000000000c80000000000000000000000000000000000000000000000000000000002faf0800000000000000000000000000000000000000000000000000000000002e40d20"
    );
    // C12.E2/C21.E5: encoding is pure in core; the dispatch guard refuses
    // min_net_amount == 0 before any sweep is submitted.
    let zero_item = SweepItem {
        terms: golden_terms(),
        min_net_amount: 0,
    };
    assert!(validate_sweep_batch(&[zero_item]).is_err());
    assert!(validate_sweep_batch(&[]).is_err());
}

#[test]
fn alloy_address_checksum_validation() {
    // Valid EIP-55 checksummed, all-lower and all-upper forms parse to the
    // same address and re-format to the checksummed form.
    let checksummed = "0xd236E1DC5e7Af453357ba92711b7f58C319b909E";
    for input in [
        checksummed,
        "0xd236e1dc5e7af453357ba92711b7f58c319b909e",
        "0xD236E1DC5E7AF453357BA92711B7F58C319B909E",
    ] {
        let addr = parse_address(input).unwrap();
        assert_eq!(format_eip55(&addr), checksummed);
    }
    // Mixed-case with a corrupted checksum is rejected.
    assert!(parse_address("0xd236e1DC5e7Af453357ba92711b7f58C319b909E").is_err());
    // Malformed addresses / bytes32 are rejected.
    assert!(parse_address("0x1234").is_err());
    assert!(parse_address("not-an-address").is_err());
    assert!(parse_address("").is_err());
    assert!(parse_bytes32("0x1234").is_err());
    assert!(parse_bytes32(VERIFIED_INIT_CODE_HASH).is_ok());
}

#[test]
fn small_deposit_is_never_seized() {
    let res = quote(500_000, 1_000_000, 100, 0, false);
    assert!(!res.sweepable);
    assert_eq!(res.net_amount, 0);
}

#[test]
fn customer_pays_gross_up_delivers_full_net_amount() {
    let res = quote(50_000_000, 1_000_000, 100, 0, true);
    assert!(res.sweepable);
    assert!(res.net_amount >= 50_000_000);
    assert_eq!(
        res.gross_amount,
        res.platform_fee + res.operator_fee + res.net_amount
    );
}

#[test]
fn c_core_fee_ceil_and_zero_fee_unsweepable() {
    // Documented core fix (CORE-1): Solidity ceiling rounding. The
    // pre-core node floor copy quoted 9 for 999 units at 100 bps.
    assert_eq!(ceil_bps_fee(999, 100), 10);
    assert_eq!(ceil_bps_fee(1, 100), 1);
    let res = quote(999_999, 0, 100, 0, false);
    assert_eq!(res.platform_bps_fee, 10_000);
    // Documented core fix: zero-fee terms are unsweepable (Solidity
    // C7.E2); the pre-core copy quoted them sweepable.
    assert!(!quote(50_000_000, 0, 0, 0, false).sweepable);
    let operator_present_zero_bps = quote_split(&SplitRequest {
        amount: 50_000_000,
        token_decimals: 6,
        flat_fee_usd_micros: 1_000_000,
        platform_fee_bps: 100,
        operator_fee_bps: 0,
        has_operator: true,
        customer_pays: false,
    })
    .unwrap();
    assert!(!operator_present_zero_bps.sweepable);
    // Exact at u128::MAX instead of the pre-core overflow error.
    assert!(
        quote_split(&SplitRequest {
            amount: u128::MAX,
            token_decimals: 6,
            flat_fee_usd_micros: 0,
            platform_fee_bps: 100,
            operator_fee_bps: 200,
            has_operator: true,
            customer_pays: false,
        })
        .is_ok()
    );
}

#[test]
fn test_salt_binds_project() {
    let factory = parse_address("0x1d1499e622D69689cdf9004d05Ec547d650Ff211").unwrap();
    let init_hash = parse_bytes32(VERIFIED_INIT_CODE_HASH).unwrap();
    let tenant = uuid::Uuid::new_v4();
    let oid_a =
        derive_invoice_order_id(tenant.as_bytes(), uuid::Uuid::new_v4().as_bytes(), "inv-1")
            .unwrap();
    let oid_b =
        derive_invoice_order_id(tenant.as_bytes(), uuid::Uuid::new_v4().as_bytes(), "inv-1")
            .unwrap();
    assert_ne!(oid_a, oid_b);

    let base_terms = |oid| DepositTerms {
        recipient: parse_address("0x000000000000000000000000000000000000A001").unwrap(),
        operator_collector: ZERO_ADDRESS,
        order_id: oid,
        token: parse_address(BASE_MAINNET_USDC).unwrap(),
        expected_decimals: 6,
        flat_fee_usd_micros: 1_000_000,
        platform_fee_bps: 100,
        operator_fee_bps: 0,
        min_gross_amount: 50_000_000,
    };
    let (salt_a, dep_a) = derive_deposit_address(8453, &factory, &init_hash, &base_terms(oid_a));
    let (salt_b, dep_b) = derive_deposit_address(8453, &factory, &init_hash, &base_terms(oid_b));
    assert_ne!(salt_a, salt_b);
    assert_ne!(dep_a, dep_b);
}

#[test]
fn c_core_state_vocabulary_round_trips() {
    use sweeproute_core::state::{BatchStatus, InvoiceStatus, SweepItemStatus};
    for (status, wire) in [
        (InvoiceStatus::Pending, "pending"),
        (InvoiceStatus::Confirming, "confirming"),
        (InvoiceStatus::Confirmed, "confirmed"),
        (InvoiceStatus::Swept, "swept"),
    ] {
        assert_eq!(status.as_str(), wire);
        assert_eq!(InvoiceStatus::parse_status(wire).unwrap(), status);
    }
    assert!(InvoiceStatus::Pending.can_transition_to(InvoiceStatus::Confirmed));
    assert!(!InvoiceStatus::Swept.can_transition_to(InvoiceStatus::Pending));
    assert_eq!(
        BatchStatus::parse_status("submission_unknown").unwrap(),
        BatchStatus::SubmissionUnknown
    );
    for code in 0..=5u8 {
        assert_eq!(SweepItemStatus::from_code(code).unwrap().code(), code);
    }
    assert!(SweepItemStatus::from_code(6).is_err());
}
