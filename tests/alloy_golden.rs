//! Golden-vector parity proofs for the shared Alloy crate (CONTRACTS.md C12).
//!
//! The expected salt, deposit address and calldata below are the exact values
//! the pre-migration hand-rolled implementation produced (and that
//! `sweeproute-contracts` verifies). If Alloy encoding ever diverges by one
//! byte, these tests fail. They live in the node's `tests/` so
//! `scripts/verify_contracts.py` can map contract clauses to them; the shared
//! crate carries the same vectors as unit tests.

use sweeproute_evm::{
    compute_stablecoin_split, derive_deposit_address, derive_project_order_id,
    encode_sweep_many_calldata, format_eip55, normalize_order_id, parse_address, parse_bytes32,
    DepositTerms, EvmAddress, EvmU256, SweepBatchItem, BASE_MAINNET_USDC, VERIFIED_INIT_CODE_HASH,
};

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
        min_gross_amount: EvmU256::from(50_000_000u64),
    }
}

#[test]
fn alloy_create2_golden_vector_identical() {
    let factory = parse_address("0x1d1499e622D69689cdf9004d05Ec547d650Ff211").unwrap();
    let init_hash = parse_bytes32(VERIFIED_INIT_CODE_HASH).unwrap();
    let (salt, dep) = derive_deposit_address(8453, &factory, &init_hash, &golden_terms());
    assert_eq!(
        salt.to_string(),
        "0x545cb0d85983f3ccbbac5736bf40fd8b61c46400a8399acedcb56044105cdfa5"
    );
    assert_eq!(
        format_eip55(&dep),
        "0x886720A23dB65B9bB1bc49E7CC6096F024cb97AB"
    );
    assert_eq!(
        normalize_order_id("golden-order-1").unwrap().to_string(),
        "0xf6abcee61f40318133e4923c1b9779e013fcc05f3b827ed187b2989b744ec146"
    );
}

#[test]
fn golden_vector_matches_solidity_byte_for_byte() {
    // Same vector as alloy_create2_golden_vector_identical; this name is the
    // pre-existing C2.E1 contract proof and must keep mapping after the move
    // to the shared crate.
    let factory = parse_address("0x1d1499e622D69689cdf9004d05Ec547d650Ff211").unwrap();
    let init_hash = parse_bytes32(VERIFIED_INIT_CODE_HASH).unwrap();
    let (salt, dep) = derive_deposit_address(8453, &factory, &init_hash, &golden_terms());
    assert_eq!(
        salt.to_string(),
        "0x545cb0d85983f3ccbbac5736bf40fd8b61c46400a8399acedcb56044105cdfa5"
    );
    assert_eq!(
        format_eip55(&dep),
        "0x886720A23dB65B9bB1bc49E7CC6096F024cb97AB"
    );
}

#[test]
fn alloy_sweep_many_calldata_golden_identical() {
    let item = SweepBatchItem {
        terms: golden_terms(),
        min_net_amount: EvmU256::from(48_500_000u64),
    };
    let calldata = encode_sweep_many_calldata(&[item]).unwrap();
    assert!(
        calldata.starts_with("0xde7b4662"),
        "selector from sol! binding"
    );
    assert_eq!(
        calldata,
        "0xde7b466200000000000000000000000000000000000000000000000000000000000000200000000000000000000000000000000000000000000000000000000000000001000000000000000000000000000000000000000000000000000000000000a00100000000000000000000000000000000000000000000000000000000000009e2f6abcee61f40318133e4923c1b9779e013fcc05f3b827ed187b2989b744ec146000000000000000000000000a0cb889707d426a7a386870a03bc70d1b0697598000000000000000000000000000000000000000000000000000000000000000600000000000000000000000000000000000000000000000000000000000f4240000000000000000000000000000000000000000000000000000000000000006400000000000000000000000000000000000000000000000000000000000000c80000000000000000000000000000000000000000000000000000000002faf0800000000000000000000000000000000000000000000000000000000002e40d20"
    );
    // C12.E2: encoding refuses min_net_amount == 0 at the crate boundary.
    let zero_item = SweepBatchItem {
        terms: golden_terms(),
        min_net_amount: EvmU256::ZERO,
    };
    assert!(encode_sweep_many_calldata(&[zero_item]).is_err());
}

#[test]
fn alloy_address_checksum_validation() {
    // Valid EIP-55 checksummed, all-lower and all-upper forms parse to the
    // same address and re-format to the checksummed form.
    let checksummed = "0x886720A23dB65B9bB1bc49E7CC6096F024cb97AB";
    for input in [
        checksummed,
        "0x886720a23db65b9bb1bc49e7cc6096f024cb97ab",
        "0x886720A23DB65B9BB1BC49E7CC6096F024CB97AB",
    ] {
        let addr = parse_address(input).unwrap();
        assert_eq!(format_eip55(&addr), checksummed);
    }
    // Mixed-case with a corrupted checksum is rejected (previously accepted).
    assert!(parse_address("0x886720a23dB65B9bB1bc49E7CC6096F024cb97AB").is_err());
    // Malformed addresses / bytes32 are rejected.
    assert!(parse_address("0x1234").is_err());
    assert!(parse_address("not-an-address").is_err());
    assert!(parse_address("").is_err());
    assert!(parse_bytes32("0x1234").is_err());
    assert!(parse_bytes32(VERIFIED_INIT_CODE_HASH).is_ok());
}

#[test]
fn small_deposit_is_never_seized() {
    let res = compute_stablecoin_split(500_000, 6, 1_000_000, 100, 0, false).unwrap();
    assert!(!res.sweepable);
    assert_eq!(res.net_amount, 0);
}

#[test]
fn customer_pays_gross_up_delivers_full_net_amount() {
    let res = compute_stablecoin_split(50_000_000, 6, 1_000_000, 100, 0, true).unwrap();
    assert!(res.sweepable);
    assert!(res.net_amount >= 50_000_000);
    assert_eq!(
        res.gross_amount,
        res.platform_fee + res.operator_fee + res.net_amount
    );
}

#[test]
fn test_salt_binds_project() {
    let factory = parse_address("0x1d1499e622D69689cdf9004d05Ec547d650Ff211").unwrap();
    let init_hash = parse_bytes32(VERIFIED_INIT_CODE_HASH).unwrap();
    let tenant = uuid::Uuid::new_v4();
    let oid_a = derive_project_order_id(tenant, uuid::Uuid::new_v4(), "inv-1").unwrap();
    let oid_b = derive_project_order_id(tenant, uuid::Uuid::new_v4(), "inv-1").unwrap();
    assert_ne!(oid_a, oid_b);

    let base_terms = |oid| DepositTerms {
        recipient: parse_address("0x000000000000000000000000000000000000A001").unwrap(),
        operator_collector: EvmAddress::ZERO,
        order_id: oid,
        token: parse_address(BASE_MAINNET_USDC).unwrap(),
        expected_decimals: 6,
        flat_fee_usd_micros: 1_000_000,
        platform_fee_bps: 100,
        operator_fee_bps: 0,
        min_gross_amount: EvmU256::from(50_000_000u64),
    };
    let (salt_a, dep_a) = derive_deposit_address(8453, &factory, &init_hash, &base_terms(oid_a));
    let (salt_b, dep_b) = derive_deposit_address(8453, &factory, &init_hash, &base_terms(oid_b));
    assert_ne!(salt_a, salt_b);
    assert_ne!(dep_a, dep_b);
}
