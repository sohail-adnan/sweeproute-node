//! Shared SweepRoute EVM primitives on Alloy (`alloy-primitives` + `alloy-sol-types`).
//!
//! Replaces the hand-rolled keccak256 / CREATE2 / EIP-55 / ABI word-packing that
//! used to live in the node's `create2.rs` and `sweeper.rs` (issues #57, #58).
//! Golden vectors in the tests below pin byte-for-byte parity with the
//! pre-migration implementation and with `sweeproute-contracts`.
//!
//! This crate is the single home for EVM derivation/encoding so the cloud repo
//! can depend on the same crate instead of duplicating hand-rolled code
//! (cloud issue #29). It contains no signing keys and no provider/network code.

use std::str::FromStr;

use alloy_primitives::{keccak256, Address, B256, U256};
use alloy_sol_types::{SolCall, SolValue};
use serde::Serialize;

pub use alloy_primitives::{
    keccak256, Address as EvmAddress, B256 as EvmB256, U256 as EvmU256,
};

pub const VERIFIED_INIT_CODE_HASH: &str =
    "0x676b5e0c561dedc9e794f256bead8c50e099a00ec6b19424a6e0d69baf7db072";

pub const BPS_DENOMINATOR: u128 = 10_000;
pub const USD_MICROS_SCALE: u128 = 1_000_000;
pub const MAX_PLATFORM_FLAT_USD_MICROS: u32 = 1_000_000;
pub const MAX_PLATFORM_FEE_BPS: u16 = 100;
pub const MAX_OPERATOR_FEE_BPS: u16 = 1_500;
pub const MAX_BATCH_SIZE: usize = 50;

pub const BASE_MAINNET_USDC: &str = "0x833589fCD6eDb6E08f4c7C32D4f71b54bdA02913";
pub const BASE_SEPOLIA_USDC: &str = "0x036CbD53842c5426634e7929541eC2318f3dCF7e";
pub const BSC_MAINNET_USDT: &str = "0x55d398326f99059fF775485246999027B3197955";

/// Immutable v1 deposit terms committed in the CREATE2 salt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DepositTerms {
    pub recipient: Address,
    pub operator_collector: Address,
    pub order_id: B256,
    pub token: Address,
    pub expected_decimals: u8,
    pub flat_fee_usd_micros: u32,
    pub platform_fee_bps: u16,
    pub operator_fee_bps: u16,
    pub min_gross_amount: U256,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SplitResult {
    pub gross_amount: u128,
    pub platform_fee: u128,
    pub operator_fee: u128,
    pub net_amount: u128,
    pub sweepable: bool,
}

mod bindings {
    use alloy_sol_types::sol;

    sol! {
        struct DepositTerms {
            address recipient;
            address operatorCollector;
            bytes32 orderId;
            address token;
            uint8 expectedDecimals;
            uint32 flatFeeUsdMicros;
            uint16 platformFeeBps;
            uint16 operatorFeeBps;
            uint256 minGrossAmount;
        }

        struct SweepItem {
            DepositTerms terms;
            uint256 minNetAmount;
        }

        function sweepMany(SweepItem[] calldata items) external;
    }
}

impl From<&DepositTerms> for bindings::DepositTerms {
    fn from(t: &DepositTerms) -> Self {
        Self {
            recipient: t.recipient,
            operatorCollector: t.operator_collector,
            orderId: t.order_id,
            token: t.token,
            expectedDecimals: t.expected_decimals,
            flatFeeUsdMicros: t.flat_fee_usd_micros,
            platformFeeBps: t.platform_fee_bps,
            operatorFeeBps: t.operator_fee_bps,
            minGrossAmount: t.min_gross_amount,
        }
    }
}

/// One `sweepMany()` batch entry: committed terms plus the minimum net amount.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SweepBatchItem {
    pub terms: DepositTerms,
    pub min_net_amount: U256,
}

/// Parses an EVM address with Alloy. Mixed-case input must carry a valid
/// EIP-55 checksum (Alloy's `FromStr` alone does not enforce it); all-lower
/// and all-upper input is accepted per EIP-55 convention. The `0x` prefix
/// stays optional for compatibility with previously stored/configured values.
pub fn parse_address(input: &str) -> Result<Address, String> {
    let trimmed = input.trim();
    let hex_part = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))
        .unwrap_or(trimmed);
    let addr = Address::from_str(trimmed).map_err(|e| format!("invalid address: {e}"))?;
    let has_lower = hex_part.bytes().any(|b| b.is_ascii_lowercase());
    let has_upper = hex_part.bytes().any(|b| b.is_ascii_uppercase());
    if has_lower && has_upper && addr.to_checksum(None) != format!("0x{hex_part}") {
        return Err("invalid EIP-55 checksum".to_string());
    }
    Ok(addr)
}

/// Parses a 32-byte hash/word with Alloy (`0x` prefix optional, as before).
pub fn parse_bytes32(input: &str) -> Result<B256, String> {
    B256::from_str(input.trim()).map_err(|e| format!("invalid bytes32: {e}"))
}

/// EIP-55 checksummed display form.
pub fn format_eip55(addr: &Address) -> String {
    addr.to_checksum(None)
}

pub fn normalize_order_id(input: &str) -> Result<B256, String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err("orderId cannot be empty".to_string());
    }
    if (trimmed.starts_with("0x") || trimmed.starts_with("0X")) && trimmed.len() == 66 {
        return parse_bytes32(trimmed);
    }
    Ok(keccak256(trimmed.as_bytes()))
}

/// Binds tenant_id + project_id + order_id into the `bytes32` orderId committed
/// in the CREATE2 salt, so two projects can never derive the same deposit
/// address even with identical orderId/recipient/fees.
pub fn derive_project_order_id(
    tenant_id: uuid::Uuid,
    project_id: uuid::Uuid,
    order_id: &str,
) -> Result<B256, String> {
    let trimmed = order_id.trim();
    if trimmed.is_empty() {
        return Err("orderId cannot be empty".to_string());
    }
    let mut buf = Vec::with_capacity(14 + 16 + 16 + trimmed.len());
    buf.extend_from_slice(b"sweeproute:v1:");
    buf.extend_from_slice(tenant_id.as_bytes());
    buf.extend_from_slice(project_id.as_bytes());
    buf.extend_from_slice(trimmed.as_bytes());
    Ok(keccak256(&buf))
}

/// Returns the strictly allowlisted `(token_address, symbol, decimals)` for a
/// supported v1 chain.
pub fn pinned_token_for_chain(chain_id: u64) -> Option<(&'static str, &'static str, u8)> {
    match chain_id {
        8453 => Some((BASE_MAINNET_USDC, "USDC", 6)),
        84532 => Some((BASE_SEPOLIA_USDC, "USDC", 6)),
        56 => Some((BSC_MAINNET_USDT, "USDT", 18)),
        _ => None,
    }
}

/// Exact match of `SweepFactory.deriveSalt(DepositTerms)`:
/// `keccak256(abi.encode(chainId, factory, recipient, operatorCollector,
/// orderId, token, expectedDecimals, flatFeeUsdMicros, platformFeeBps,
/// operatorFeeBps, minGrossAmount))`, encoded by `alloy-sol-types`.
pub fn derive_salt(chain_id: u64, factory: &Address, t: &DepositTerms) -> B256 {
    let encoded = (
        U256::from(chain_id),
        *factory,
        t.recipient,
        t.operator_collector,
        t.order_id,
        t.token,
        // uint8/uint32/uint16 ABI-encode to the same 32-byte word as
        // uint256, so widening here is byte-identical to deriveSalt.
        U256::from(t.expected_decimals),
        U256::from(t.flat_fee_usd_micros),
        U256::from(t.platform_fee_bps),
        U256::from(t.operator_fee_bps),
        t.min_gross_amount,
    )
        .abi_encode();
    keccak256(&encoded)
}

/// CREATE2 deposit address via Alloy `Address::create2` (EIP-1014).
pub fn derive_deposit_address(
    chain_id: u64,
    factory: &Address,
    init_code_hash: &B256,
    terms: &DepositTerms,
) -> (B256, Address) {
    let salt = derive_salt(chain_id, factory, terms);
    (salt, factory.create2(salt, *init_code_hash))
}

/// Encodes `SweepFactory.sweepMany((DepositTerms,uint256)[])` via `sol!`
/// bindings; the selector comes from the binding, not a hand-built signature.
pub fn encode_sweep_many_calldata(items: &[SweepBatchItem]) -> Result<String, String> {
    if items.is_empty() {
        return Err("empty batch".to_string());
    }
    if items.len() > MAX_BATCH_SIZE {
        return Err(format!("batch exceeds MAX_BATCH_SIZE={MAX_BATCH_SIZE}"));
    }
    if items.iter().any(|item| item.min_net_amount.is_zero()) {
        return Err("min_net_amount must be > 0 for every sweep item".to_string());
    }
    let call = bindings::sweepManyCall {
        items: items
            .iter()
            .map(|item| bindings::SweepItem {
                terms: bindings::DepositTerms::from(&item.terms),
                minNetAmount: item.min_net_amount,
            })
            .collect(),
    };
    Ok(format!(
        "0x{}",
        alloy_primitives::hex::encode(call.abi_encode())
    ))
}

/// Computes exact split for pinned USD stablecoins. Never seizes 100%
/// (`sweepable = false` if `net == 0`). Fee maths stays on `u128` here;
/// moving it to checked `U256` ops is tracked separately (node issue #59).
pub fn compute_stablecoin_split(
    base_amount: u128,
    token_decimals: u8,
    flat_fee_usd_micros: u32,
    platform_bps: u16,
    operator_bps: u16,
    customer_pays: bool,
) -> Result<SplitResult, String> {
    if flat_fee_usd_micros > MAX_PLATFORM_FLAT_USD_MICROS {
        return Err("flatFeeUsdMicros exceeds $1.00 cap".to_string());
    }
    if platform_bps > MAX_PLATFORM_FEE_BPS {
        return Err("platformFeeBps exceeds 100 bps cap".to_string());
    }
    if operator_bps > MAX_OPERATOR_FEE_BPS {
        return Err("operatorFeeBps exceeds 1500 bps cap".to_string());
    }

    let scale = 10u128
        .checked_pow(u32::from(token_decimals))
        .ok_or_else(|| "token decimals overflow".to_string())?;
    let flat = u128::from(flat_fee_usd_micros)
        .checked_mul(scale)
        .ok_or_else(|| "flat fee overflow".to_string())?
        / USD_MICROS_SCALE;

    let total_bps = u128::from(platform_bps) + u128::from(operator_bps);
    let gross = if customer_pays {
        let denom = BPS_DENOMINATOR.saturating_sub(total_bps);
        let num = (base_amount.saturating_add(flat))
            .checked_mul(BPS_DENOMINATOR)
            .ok_or_else(|| "gross-up overflow".to_string())?;
        (num + denom - 1) / denom
    } else {
        base_amount
    };

    // Checked ops only: gross * bps can overflow u128 for adversarial
    // amounts (wrap in release / panic in debug on the money path).
    let plat_fee = flat
        .checked_add(
            gross
                .checked_mul(u128::from(platform_bps))
                .ok_or_else(|| "platform fee overflow".to_string())?
                / BPS_DENOMINATOR,
        )
        .ok_or_else(|| "platform fee overflow".to_string())?;
    let op_fee = gross
        .checked_mul(u128::from(operator_bps))
        .ok_or_else(|| "operator fee overflow".to_string())?
        / BPS_DENOMINATOR;
    let total_fees = plat_fee
        .checked_add(op_fee)
        .ok_or_else(|| "total fee overflow".to_string())?;

    if gross == 0 || total_fees >= gross {
        Ok(SplitResult {
            gross_amount: gross,
            platform_fee: plat_fee,
            operator_fee: op_fee,
            net_amount: 0,
            sweepable: false,
        })
    } else {
        Ok(SplitResult {
            gross_amount: gross,
            platform_fee: plat_fee,
            operator_fee: op_fee,
            net_amount: gross - total_fees,
            sweepable: true,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn golden_terms() -> DepositTerms {
        DepositTerms {
            recipient: parse_address("0x000000000000000000000000000000000000A001").unwrap(),
            operator_collector: parse_address("0x00000000000000000000000000000000000009E2")
                .unwrap(),
            order_id: normalize_order_id("golden-order-1").unwrap(),
            token: parse_address("0xa0Cb889707d426A7A386870A03bc70d1b0697598").unwrap(),
            expected_decimals: 6,
            flat_fee_usd_micros: 1_000_000,
            platform_fee_bps: 100,
            operator_fee_bps: 200,
            min_gross_amount: U256::from(50_000_000u64),
        }
    }

    #[test]
    fn golden_vector_matches_solidity_byte_for_byte() {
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
    fn golden_calldata_matches_solidity_byte_for_byte() {
        let item = SweepBatchItem {
            terms: golden_terms(),
            min_net_amount: U256::from(48_500_000u64),
        };
        assert_eq!(
            encode_sweep_many_calldata(&[item]).unwrap(),
            "0xde7b466200000000000000000000000000000000000000000000000000000000000000200000000000000000000000000000000000000000000000000000000000000001000000000000000000000000000000000000000000000000000000000000a00100000000000000000000000000000000000000000000000000000000000009e2f6abcee61f40318133e4923c1b9779e013fcc05f3b827ed187b2989b744ec146000000000000000000000000a0cb889707d426a7a386870a03bc70d1b0697598000000000000000000000000000000000000000000000000000000000000000600000000000000000000000000000000000000000000000000000000000f4240000000000000000000000000000000000000000000000000000000000000006400000000000000000000000000000000000000000000000000000000000000c80000000000000000000000000000000000000000000000000000000002faf0800000000000000000000000000000000000000000000000000000000002e40d20"
        );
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
            operator_collector: Address::ZERO,
            order_id: oid,
            token: parse_address(BASE_MAINNET_USDC).unwrap(),
            expected_decimals: 6,
            flat_fee_usd_micros: 1_000_000,
            platform_fee_bps: 100,
            operator_fee_bps: 0,
            min_gross_amount: U256::from(50_000_000u64),
        };
        let (salt_a, dep_a) =
            derive_deposit_address(8453, &factory, &init_hash, &base_terms(oid_a));
        let (salt_b, dep_b) =
            derive_deposit_address(8453, &factory, &init_hash, &base_terms(oid_b));
        assert_ne!(salt_a, salt_b);
        assert_ne!(dep_a, dep_b);
    }

    #[test]
    fn test_min_net_amount_positive() {
        let mut item = SweepBatchItem {
            terms: golden_terms(),
            min_net_amount: U256::ZERO,
        };
        assert!(encode_sweep_many_calldata(&[item.clone()]).is_err());
        item.min_net_amount = U256::from(1u64);
        assert!(encode_sweep_many_calldata(&[item]).is_ok());
    }

    #[test]
    fn fee_maths_overflow_is_error_not_wrap() {
        assert!(compute_stablecoin_split(u128::MAX, 6, 0, 100, 200, false).is_err());
        assert!(compute_stablecoin_split(u128::MAX, 18, 1_000_000, 100, 200, true).is_err());
    }
}
