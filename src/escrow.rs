//! Escrow read path (issue #122, clause C18): `pendingEscrow(address)` via
//! node-configured RPC `eth_call`. Read-only; the node never holds keys or
//! signs a claim. The browser wallet of the OLD beneficiary signs
//! `claimEscrow(to)` and pays gas.

use serde_json::{json, Value};

use sweeproute_core::evm::{format_eip55, keccak256, Address};

fn selector(sig: &str) -> [u8; 4] {
    let h = keccak256(sig.as_bytes());
    [h[0], h[1], h[2], h[3]]
}

fn encode_address_call(sig: &str, addr: &Address) -> String {
    // ABI word for an address: 12 zero bytes + 20 address bytes.
    let mut buf = Vec::with_capacity(36);
    buf.extend_from_slice(&selector(sig));
    buf.extend_from_slice(&[0u8; 12]);
    buf.extend_from_slice(addr.as_slice());
    format!("0x{}", hex::encode(buf))
}

pub fn encode_pending_escrow_calldata(beneficiary: &Address) -> String {
    encode_address_call("pendingEscrow(address)", beneficiary)
}

/// Verify the configured RPC endpoint is serving the expected chain.
pub async fn verify_rpc_chain_id(
    http: &reqwest::Client,
    rpc_url: &str,
    expected_chain_id: u64,
) -> Result<(), String> {
    let body = json!({
        "jsonrpc": "2.0", "id": 1, "method": "eth_chainId", "params": []
    });
    let resp: Value = http
        .post(rpc_url)
        .json(&body)
        .send()
        .await
        .map_err(|e| format!("rpc chain id request failed: {e}"))?
        .error_for_status()
        .map_err(|e| format!("rpc chain id HTTP status error: {e}"))?
        .json()
        .await
        .map_err(|e| format!("rpc chain id response parse failed: {e}"))?;
    if let Some(err) = resp.get("error") {
        return Err(format!("rpc eth_chainId error: {err}"));
    }
    let chain_id = resp
        .get("result")
        .and_then(Value::as_str)
        .ok_or_else(|| "rpc eth_chainId missing result".to_string())
        .and_then(crate::watcher::parse_hex_u64)?;
    if chain_id != expected_chain_id {
        return Err(format!(
            "rpc eth_chainId mismatch: expected {expected_chain_id}, got {chain_id}"
        ));
    }
    Ok(())
}

#[cfg(test)]
pub fn encode_claim_escrow_calldata(to: &Address) -> String {
    encode_address_call("claimEscrow(address)", to)
}

/// Decode an ABI uint256 (32-byte big-endian hex) to a decimal string.
/// Exact for the full uint256 range (escrow balances can exceed u128);
/// this is display decoding only, no money rule lives here (C21).
pub fn decode_uint256_decimal(hex_str: &str) -> Result<String, String> {
    let clean = hex_str.trim().strip_prefix("0x").unwrap_or(hex_str.trim());
    if clean.is_empty() || clean.len() > 64 || !clean.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err("invalid uint256 return data".to_string());
    }
    let padded = format!("{clean:0>64}");
    let bytes = hex::decode(&padded).map_err(|e| e.to_string())?;
    // Base-256 -> base-10 digit conversion, most significant byte first.
    let mut digits: Vec<u8> = vec![0];
    for byte in bytes {
        let mut carry = u32::from(byte);
        for digit in &mut digits {
            let value = u32::from(*digit) * 256 + carry;
            *digit = (value % 10) as u8;
            carry = value / 10;
        }
        while carry > 0 {
            digits.push((carry % 10) as u8);
            carry /= 10;
        }
    }
    while digits.len() > 1 && digits.last() == Some(&0) {
        digits.pop();
    }
    Ok(digits.iter().rev().map(|d| char::from(b'0' + d)).collect())
}

/// Read `pendingEscrow[beneficiary]` from `factory` via JSON-RPC eth_call.
pub async fn fetch_pending_escrow(
    http: &reqwest::Client,
    rpc_url: &str,
    factory: &Address,
    beneficiary: &Address,
) -> Result<String, String> {
    let body = json!({
        "jsonrpc": "2.0", "id": 1, "method": "eth_call",
        "params": [{
            "to": format_eip55(factory),
            "data": encode_pending_escrow_calldata(beneficiary),
        }, "latest"]
    });
    let resp: Value = http
        .post(rpc_url)
        .json(&body)
        .send()
        .await
        .map_err(|e| format!("rpc request failed: {e}"))?
        .error_for_status()
        .map_err(|e| format!("rpc HTTP status error: {e}"))?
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
    use sweeproute_core::evm::parse_address;

    #[tokio::test]
    async fn test_escrow_rpc_chain_id_must_match() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            for chain_id in ["0x1", "0x14a34"] {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut buf = [0u8; 4096];
                let _ = tokio::io::AsyncReadExt::read(&mut socket, &mut buf)
                    .await
                    .unwrap();
                let body = json!({ "jsonrpc": "2.0", "id": 1, "result": chain_id }).to_string();
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                tokio::io::AsyncWriteExt::write_all(&mut socket, response.as_bytes())
                    .await
                    .unwrap();
            }
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 4096];
            let _ = tokio::io::AsyncReadExt::read(&mut socket, &mut buf)
                .await
                .unwrap();
            let body = json!({ "jsonrpc": "2.0", "id": 1, "result": "0x14a34" }).to_string();
            let response = format!(
                "HTTP/1.1 503 Service Unavailable\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            tokio::io::AsyncWriteExt::write_all(&mut socket, response.as_bytes())
                .await
                .unwrap();
        });
        let http = reqwest::Client::new();
        let url = format!("http://{addr}");
        assert!(verify_rpc_chain_id(&http, &url, 84532)
            .await
            .unwrap_err()
            .contains("eth_chainId mismatch"));
        assert!(verify_rpc_chain_id(&http, &url, 84532).await.is_ok());
        assert!(verify_rpc_chain_id(&http, &url, 84532)
            .await
            .unwrap_err()
            .contains("HTTP status error"));
        server.await.unwrap();
    }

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
