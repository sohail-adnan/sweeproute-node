//! Escrow read path (issue #122, clause C18): `pendingEscrow(address)` via
//! node-configured RPC `eth_call`. Read-only; the node never holds keys or
//! signs a claim. The browser wallet of the OLD beneficiary signs
//! `claimEscrow(to)` and pays gas.

use serde_json::{json, Value};

use crate::create2::{keccak256, push_addr};

fn selector(sig: &str) -> [u8; 4] {
    let h = keccak256(sig.as_bytes());
    [h[0], h[1], h[2], h[3]]
}

fn encode_address_call(sig: &str, addr: &[u8; 20]) -> String {
    let mut buf = Vec::with_capacity(36);
    buf.extend_from_slice(&selector(sig));
    push_addr(&mut buf, addr);
    format!("0x{}", hex::encode(buf))
}

pub fn encode_pending_escrow_calldata(beneficiary: &[u8; 20]) -> String {
    encode_address_call("pendingEscrow(address)", beneficiary)
}

pub fn encode_claim_escrow_calldata(to: &[u8; 20]) -> String {
    encode_address_call("claimEscrow(address)", to)
}

/// Decode an ABI uint256 (32-byte big-endian hex) to a decimal string.
pub fn decode_uint256_decimal(hex_str: &str) -> Result<String, String> {
    let clean = hex_str.trim().strip_prefix("0x").unwrap_or(hex_str.trim());
    if clean.is_empty() || clean.len() > 64 || !clean.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err("invalid uint256 return data".to_string());
    }
    let padded = format!("{clean:0>64}");
    // Base-10^9 limbs, multiply-accumulate per byte. No float, no overflow.
    let mut limbs: Vec<u32> = vec![0];
    for i in (0..64).step_by(2) {
        let byte = u32::from_str_radix(&padded[i..i + 2], 16).map_err(|e| e.to_string())?;
        let mut carry = byte;
        for limb in limbs.iter_mut() {
            let cur = u64::from(*limb) * 256 + u64::from(carry);
            *limb = (cur % 1_000_000_000) as u32;
            carry = (cur / 1_000_000_000) as u32;
        }
        while carry > 0 {
            limbs.push(carry % 1_000_000_000);
            carry /= 1_000_000_000;
        }
    }
    let mut out = limbs.last().copied().unwrap_or(0).to_string();
    for limb in limbs.iter().rev().skip(1) {
        out.push_str(&format!("{limb:09}"));
    }
    Ok(out)
}

/// Read `pendingEscrow[beneficiary]` from `factory` via JSON-RPC eth_call.
pub async fn fetch_pending_escrow(
    http: &reqwest::Client,
    rpc_url: &str,
    factory: &[u8; 20],
    beneficiary: &[u8; 20],
) -> Result<String, String> {
    let body = json!({
        "jsonrpc": "2.0", "id": 1, "method": "eth_call",
        "params": [{
            "to": format!("0x{}", hex::encode(factory)),
            "data": encode_pending_escrow_calldata(beneficiary),
        }, "latest"]
    });
    let resp: Value = http
        .post(rpc_url)
        .json(&body)
        .send()
        .await
        .map_err(|e| format!("rpc request failed: {e}"))?
        .json()
        .await
        .map_err(|e| format!("rpc response parse failed: {e}"))?;
    if let Some(err) = resp.get("error") {
        return Err(format!("rpc eth_call error: {err}"));
    }
    let result = resp
        .get("result")
        .and_then(Value::as_str)
        .ok_or_else(|| "rpc eth_call missing result".to_string())?;
    decode_uint256_decimal(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::create2::parse_address;

    #[test]
    fn test_escrow_calldata_exact_vectors() {
        let addr = parse_address("0x1111111111111111111111111111111111111111").unwrap();
        assert_eq!(
            encode_claim_escrow_calldata(&addr),
            "0xf9b0631e0000000000000000000000001111111111111111111111111111111111111111"
        );
        assert_eq!(
            encode_pending_escrow_calldata(&addr),
            "0x6d5ddf710000000000000000000000001111111111111111111111111111111111111111"
        );
    }

    #[test]
    fn test_decode_uint256_decimal_exact() {
        assert_eq!(decode_uint256_decimal("0x0").unwrap(), "0");
        // 47.5 USDC in 6-decimal smallest units.
        assert_eq!(
            decode_uint256_decimal(
                "0x0000000000000000000000000000000000000000000000000000000002d4cae0"
            )
            .unwrap(),
            "47500000"
        );
        assert_eq!(
            decode_uint256_decimal(
                "0xffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff"
            )
            .unwrap(),
            "115792089237316195423570985008687907853269984665640564039457584007913129639935"
        );
        assert!(decode_uint256_decimal("0xzz").is_err());
        assert!(decode_uint256_decimal("").is_err());
    }
}
