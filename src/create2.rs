//! Immutable v1 DepositTerms CREATE2 derivation, pinned token allowlist, and non-seizing fee math.
//! Cross-verified byte-for-byte against `sweeproute-contracts` golden vectors.

use serde::Serialize;
use tiny_keccak::{Hasher, Keccak};

pub const ZERO_ADDRESS: [u8; 20] = [0u8; 20];
pub const VERIFIED_INIT_CODE_HASH: &str =
    "0x767bdd18ac3ec41d8e9b6ad29594333b1b5079f4241c1b74bc7084e6bd5d36e8";

pub const BPS_DENOMINATOR: u128 = 10_000;
pub const USD_MICROS_SCALE: u128 = 1_000_000;
pub const MAX_PLATFORM_FLAT_USD_MICROS: u32 = 1_000_000;
pub const MAX_PLATFORM_FEE_BPS: u16 = 100;
pub const MAX_OPERATOR_FEE_BPS: u16 = 1_500;
pub const MAX_BATCH_SIZE: usize = 50;

pub const BASE_MAINNET_USDC: &str = "0x833589fCD6eDb6E08f4c7C32D4f71b54bdA02913";
pub const BASE_SEPOLIA_USDC: &str = "0x036CbD53842c5426634e7929541eC2318f3dCF7e";
pub const BSC_MAINNET_USDT: &str = "0x55d398326f99059fF775485246999027B3197955";

#[derive(Debug, Clone)]
pub struct DepositTermsRaw {
    pub recipient: [u8; 20],
    pub operator_collector: [u8; 20],
    pub order_id: [u8; 32],
    pub token: [u8; 20],
    pub expected_decimals: u8,
    pub flat_fee_usd_micros: u32,
    pub platform_fee_bps: u16,
    pub operator_fee_bps: u16,
    pub min_gross_amount: u128,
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

pub fn keccak256(data: &[u8]) -> [u8; 32] {
    let mut h = Keccak::v256();
    let mut out = [0u8; 32];
    h.update(data);
    h.finalize(&mut out);
    out
}

pub fn parse_address(input: &str) -> Result<[u8; 20], String> {
    let hex_str = input
        .trim()
        .strip_prefix("0x")
        .or_else(|| input.trim().strip_prefix("0X"))
        .unwrap_or(input.trim());
    if hex_str.len() != 40 {
        return Err(format!("invalid address length: {}", hex_str.len()));
    }
    let bytes = hex::decode(hex_str).map_err(|e| format!("invalid hex address: {e}"))?;
    let mut out = [0u8; 20];
    out.copy_from_slice(&bytes);
    Ok(out)
}

pub fn parse_bytes32(input: &str) -> Result<[u8; 32], String> {
    let hex_str = input
        .trim()
        .strip_prefix("0x")
        .or_else(|| input.trim().strip_prefix("0X"))
        .unwrap_or(input.trim());
    if hex_str.len() != 64 {
        return Err(format!("invalid bytes32 length: {}", hex_str.len()));
    }
    let bytes = hex::decode(hex_str).map_err(|e| format!("invalid hex bytes32: {e}"))?;
    let mut out = [0u8; 32];
    out.copy_from_slice(&bytes);
    Ok(out)
}

pub fn normalize_order_id(input: &str) -> Result<[u8; 32], String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err("orderId cannot be empty".to_string());
    }
    if (trimmed.starts_with("0x") || trimmed.starts_with("0X")) && trimmed.len() == 66 {
        return parse_bytes32(trimmed);
    }
    Ok(keccak256(trimmed.as_bytes()))
}

pub fn format_eip55(addr: &[u8; 20]) -> String {
    let lower = hex::encode(addr);
    let hash = keccak256(lower.as_bytes());
    let mut out = String::with_capacity(42);
    out.push_str("0x");
    for (i, ch) in lower.chars().enumerate() {
        if ch.is_ascii_alphabetic() {
            let nibble = if i % 2 == 0 {
                (hash[i / 2] >> 4) & 0x0f
            } else {
                hash[i / 2] & 0x0f
            };
            if nibble >= 8 {
                out.push(ch.to_ascii_uppercase());
            } else {
                out.push(ch);
            }
        } else {
            out.push(ch);
        }
    }
    out
}

pub fn push_addr(buf: &mut Vec<u8>, addr: &[u8; 20]) {
    buf.extend_from_slice(&[0u8; 12]);
    buf.extend_from_slice(addr);
}

pub fn push_u64(buf: &mut Vec<u8>, v: u64) {
    buf.extend_from_slice(&[0u8; 24]);
    buf.extend_from_slice(&v.to_be_bytes());
}

pub fn push_u128(buf: &mut Vec<u8>, v: u128) {
    buf.extend_from_slice(&[0u8; 16]);
    buf.extend_from_slice(&v.to_be_bytes());
}

/// Returns the strictly allowlisted `(token_address, symbol, decimals)` for a supported v1 chain.
pub fn pinned_token_for_chain(chain_id: u64) -> Option<(&'static str, &'static str, u8)> {
    match chain_id {
        8453 => Some((BASE_MAINNET_USDC, "USDC", 6)),
        84532 => Some((BASE_SEPOLIA_USDC, "USDC", 6)),
        56 => Some((BSC_MAINNET_USDT, "USDT", 18)),
        _ => None,
    }
}

/// Exact match of `SweepFactory.deriveSalt(DepositTerms)`.
pub fn derive_salt(chain_id: u64, factory: &[u8; 20], t: &DepositTermsRaw) -> [u8; 32] {
    let mut buf = Vec::with_capacity(11 * 32);
    push_u64(&mut buf, chain_id);
    push_addr(&mut buf, factory);
    push_addr(&mut buf, &t.recipient);
    push_addr(&mut buf, &t.operator_collector);
    buf.extend_from_slice(&t.order_id);
    push_addr(&mut buf, &t.token);
    push_u64(&mut buf, u64::from(t.expected_decimals));
    push_u64(&mut buf, u64::from(t.flat_fee_usd_micros));
    push_u64(&mut buf, u64::from(t.platform_fee_bps));
    push_u64(&mut buf, u64::from(t.operator_fee_bps));
    push_u128(&mut buf, t.min_gross_amount);
    keccak256(&buf)
}

pub fn derive_deposit_address(
    chain_id: u64,
    factory: &[u8; 20],
    init_code_hash: &[u8; 32],
    terms: &DepositTermsRaw,
) -> ([u8; 32], [u8; 20]) {
    let salt = derive_salt(chain_id, factory, terms);
    let mut c2 = [0u8; 85];
    c2[0] = 0xff;
    c2[1..21].copy_from_slice(factory);
    c2[21..53].copy_from_slice(&salt);
    c2[53..85].copy_from_slice(init_code_hash);
    let digest = keccak256(&c2);
    let mut deposit = [0u8; 20];
    deposit.copy_from_slice(&digest[12..32]);
    (salt, deposit)
}

/// Computes exact split for pinned USD stablecoins. Never seizes 100% (`sweepable = false` if `net == 0`).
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

    let plat_fee = flat.saturating_add((gross * u128::from(platform_bps)) / BPS_DENOMINATOR);
    let op_fee = (gross * u128::from(operator_bps)) / BPS_DENOMINATOR;
    let total_fees = plat_fee.saturating_add(op_fee);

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

    #[test]
    fn golden_vector_matches_solidity_byte_for_byte() {
        let factory = parse_address("0x1d1499e622D69689cdf9004d05Ec547d650Ff211").unwrap();
        let token = parse_address("0xa0Cb889707d426A7A386870A03bc70d1b0697598").unwrap();
        let init_hash = parse_bytes32(VERIFIED_INIT_CODE_HASH).unwrap();
        let terms = DepositTermsRaw {
            recipient: parse_address("0x000000000000000000000000000000000000A001").unwrap(),
            operator_collector: parse_address("0x00000000000000000000000000000000000009E2").unwrap(),
            order_id: normalize_order_id("golden-order-1").unwrap(),
            token,
            expected_decimals: 6,
            flat_fee_usd_micros: 1_000_000,
            platform_fee_bps: 100,
            operator_fee_bps: 200,
            min_gross_amount: 50_000_000,
        };
        let (salt, dep) = derive_deposit_address(8453, &factory, &init_hash, &terms);
        assert_eq!(
            format!("0x{}", hex::encode(salt)),
            "0x545cb0d85983f3ccbbac5736bf40fd8b61c46400a8399acedcb56044105cdfa5"
        );
        assert_eq!(format_eip55(&dep), "0xA86616aD8A11C4FD7d66FcD2718324C034D4be53");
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
        assert_eq!(res.gross_amount, res.platform_fee + res.operator_fee + res.net_amount);
    }

    #[test]
    fn test_salt_binds_project() {
        let factory = parse_address("0x1d1499e622D69689cdf9004d05Ec547d650Ff211").unwrap();
        let token = parse_address(BASE_MAINNET_USDC).unwrap();
        let init_hash = parse_bytes32(VERIFIED_INIT_CODE_HASH).unwrap();
        let tenant = uuid::Uuid::new_v4();
        let proj_a = uuid::Uuid::new_v4();
        let proj_b = uuid::Uuid::new_v4();
        let oid_a = derive_project_order_id(tenant, proj_a, "inv-1").unwrap();
        let oid_b = derive_project_order_id(tenant, proj_b, "inv-1").unwrap();
        assert_ne!(oid_a, oid_b);

        let base_terms = |oid| DepositTermsRaw {
            recipient: parse_address("0x000000000000000000000000000000000000A001").unwrap(),
            operator_collector: ZERO_ADDRESS,
            order_id: oid,
            token,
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
}

/// Binds tenant_id + project_id + order_id into the `bytes32` orderId committed in CREATE2 salt,
/// so two projects can never derive the same deposit address even with identical orderId/recipient/fees.
pub fn derive_project_order_id(
    tenant_id: uuid::Uuid,
    project_id: uuid::Uuid,
    order_id: &str,
) -> Result<[u8; 32], String> {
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
