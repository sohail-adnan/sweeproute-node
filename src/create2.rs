//! Deterministic CREATE2 address derivation & exact fee math matching `SweepFactory.sol`.

use serde::Serialize;
use tiny_keccak::{Hasher, Keccak};

pub const ZERO_ADDRESS: [u8; 20] = [0u8; 20];
pub const DEFAULT_INIT_CODE_HASH: &str =
    "0xe36f04ca5250ef9eccb0265ec3cc53c7d73fa215fb5f42790704b23cce5067de";

pub const BPS_DENOMINATOR: u128 = 10_000;
pub const USD_MICROS_SCALE: u128 = 1_000_000;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SplitResult {
    pub gross_amount: u128,
    pub platform_fee: u128,
    pub operator_fee: u128,
    pub net_amount: u128,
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

pub fn derive_deposit_address(
    factory: &[u8; 20],
    init_code_hash: &[u8; 32],
    recipient: &[u8; 20],
    operator_collector: &[u8; 20],
    order_id: &str,
) -> ([u8; 32], [u8; 32], [u8; 20]) {
    let order_bytes32 = keccak256(order_id.as_bytes());
    let mut salt_preimage = [0u8; 96];
    salt_preimage[12..32].copy_from_slice(recipient);
    salt_preimage[44..64].copy_from_slice(operator_collector);
    salt_preimage[64..96].copy_from_slice(&order_bytes32);
    let salt = keccak256(&salt_preimage);

    let mut c2 = [0u8; 85];
    c2[0] = 0xff;
    c2[1..21].copy_from_slice(factory);
    c2[21..53].copy_from_slice(&salt);
    c2[53..85].copy_from_slice(init_code_hash);
    let digest = keccak256(&c2);
    let mut deposit = [0u8; 20];
    deposit.copy_from_slice(&digest[12..32]);
    (order_bytes32, salt, deposit)
}

/// Computes exact split for registered USD stablecoins (Base 6-dec, BSC 18-dec).
/// When `customer_pays == true`, grosses up `base_amount` so merchant receives the full `base_amount`.
pub fn compute_stablecoin_split(
    base_amount: u128,
    token_decimals: u8,
    flat_fee_usd_micros: u32,
    platform_bps: u16,
    operator_bps: u16,
    customer_pays: bool,
) -> Result<SplitResult, String> {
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
        // Solve: gross - flat - gross * total_bps / 10_000 >= base_amount (ceiling division)
        let num = (base_amount.saturating_add(flat))
            .checked_mul(BPS_DENOMINATOR)
            .ok_or_else(|| "gross-up overflow".to_string())?;
        (num + denom - 1) / denom
    } else {
        base_amount
    };

    let plat_fee = flat.saturating_add((gross * u128::from(platform_bps)) / BPS_DENOMINATOR);
    let op_fee = (gross * u128::from(operator_bps)) / BPS_DENOMINATOR;

    if plat_fee >= gross {
        Ok(SplitResult { gross_amount: gross, platform_fee: gross, operator_fee: 0, net_amount: 0 })
    } else if plat_fee + op_fee >= gross {
        Ok(SplitResult { gross_amount: gross, platform_fee: plat_fee, operator_fee: gross - plat_fee, net_amount: 0 })
    } else {
        Ok(SplitResult { gross_amount: gross, platform_fee: plat_fee, operator_fee: op_fee, net_amount: gross - plat_fee - op_fee })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn customer_pays_gross_up_delivers_full_net_amount() {
        // Merchant wants $50.00 net Base USDC (6 dec), $1.00 + 1.0% fee
        let res = compute_stablecoin_split(50_000_000, 6, 1_000_000, 100, 0, true).unwrap();
        assert!(res.net_amount >= 50_000_000);
        assert_eq!(res.gross_amount, res.platform_fee + res.operator_fee + res.net_amount);
    }

    #[test]
    fn merchant_absorbs_bsc_18_dec_two_tier() {
        let res = compute_stablecoin_split(100_000_000_000_000_000_000, 18, 1_000_000, 100, 200, false).unwrap();
        assert_eq!(res.platform_fee, 2_000_000_000_000_000_000); // $1 + 1%
        assert_eq!(res.operator_fee, 2_000_000_000_000_000_000); // 2%
        assert_eq!(res.net_amount, 96_000_000_000_000_000_000);  // $96
    }
}
