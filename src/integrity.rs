//! Startup integrity seal (P0-6, C11.E5).
//!
//! Validates pinned `INIT_CODE_HASH`, reproduces the cross-repo golden CREATE2 vector,
//! and verifies each configured RPC serves the expected `chainId` and non-empty factory bytecode.
//! Reuses `reqwest` JSON-RPC calls (no new dependency; avoids conflicting with open Alloy PR #115).

use serde::Serialize;
use serde_json::json;

use crate::create2::{
    derive_deposit_address, format_eip55, normalize_order_id, parse_address, parse_bytes32,
    DepositTermsRaw, VERIFIED_INIT_CODE_HASH,
};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChainIntegrityStatus {
    pub chain_id: u64,
    pub verified: bool,
    pub error: Option<String>,
}

/// Strictly validates `INIT_CODE_HASH` against the proven bytecode hash and golden CREATE2 vector.
/// Refuses stale/mismatched hashes even when `ALLOW_DEV_DEFAULTS=true` with a plain-English upgrade error.
pub fn load_init_code_hash_strict(raw: Option<String>) -> Result<[u8; 32], String> {
    let supplied = raw
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| VERIFIED_INIT_CODE_HASH.to_string());
    let hash = parse_bytes32(&supplied).map_err(|e| {
        format!(
            "stale or invalid INIT_CODE_HASH ({supplied}): {e}. Remove INIT_CODE_HASH from .env or update it to {VERIFIED_INIT_CODE_HASH}."
        )
    })?;
    let expected = parse_bytes32(VERIFIED_INIT_CODE_HASH)?;
    if hash != expected {
        return Err(format!(
            "stale or invalid INIT_CODE_HASH: got {supplied}, expected {VERIFIED_INIT_CODE_HASH}. Update your .env before starting to avoid unsweepable deposit addresses."
        ));
    }
    verify_golden_prediction_vector(&hash)?;
    Ok(hash)
}

/// Verifies `init_code_hash` reproduces the pinned cross-repo golden CREATE2 salt and address.
pub fn verify_golden_prediction_vector(init_code_hash: &[u8; 32]) -> Result<(), String> {
    let factory = parse_address("0x1d1499e622D69689cdf9004d05Ec547d650Ff211")?;
    let token = parse_address("0xa0Cb889707d426A7A386870A03bc70d1b0697598")?;
    let terms = DepositTermsRaw {
        recipient: parse_address("0x000000000000000000000000000000000000A001")?,
        operator_collector: parse_address("0x00000000000000000000000000000000000009E2")?,
        order_id: normalize_order_id("golden-order-1")?,
        token,
        expected_decimals: 6,
        flat_fee_usd_micros: 1_000_000,
        platform_fee_bps: 100,
        operator_fee_bps: 200,
        min_gross_amount: 50_000_000,
    };
    let (salt, dep) = derive_deposit_address(8453, &factory, init_code_hash, &terms);
    let got_salt = format!("0x{}", hex::encode(salt));
    let expected_salt = "0x545cb0d85983f3ccbbac5736bf40fd8b61c46400a8399acedcb56044105cdfa5";
    let got_dep = format_eip55(&dep);
    let expected_dep = "0x886720A23dB65B9bB1bc49E7CC6096F024cb97AB";
    if got_salt != expected_salt || got_dep != expected_dep {
        return Err(format!(
            "golden CREATE2 vector mismatch: salt={got_salt} (expected {expected_salt}), addr={got_dep} (expected {expected_dep})"
        ));
    }
    Ok(())
}

/// Returns true only when `chain_id` has passed startup integrity verification.
pub fn is_chain_proven(
    chain_integrity: &std::collections::HashMap<u64, ChainIntegrityStatus>,
    chain_id: u64,
) -> Result<(), String> {
    match chain_integrity.get(&chain_id) {
        Some(st) if st.verified => Ok(()),
        Some(st) => Err(format!(
            "chain {chain_id} integrity unproven; refusing invoice creation ({})",
            st.error.as_deref().unwrap_or("preflight failed")
        )),
        None => Err(format!(
            "chain {chain_id} has no startup integrity record; refusing invoice creation"
        )),
    }
}

async fn json_rpc(
    http: &reqwest::Client,
    rpc_url: &str,
    method: &str,
    params: serde_json::Value,
) -> Result<serde_json::Value, String> {
    let resp = http
        .post(rpc_url)
        .json(&json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params }))
        .send()
        .await
        .map_err(|e| format!("RPC transport error ({method}): {e}"))?;
    let val: serde_json::Value = resp
        .json()
        .await
        .map_err(|e| format!("RPC JSON error ({method}): {e}"))?;
    if let Some(err) = val.get("error") {
        return Err(format!("RPC error ({method}): {err}"));
    }
    Ok(val.get("result").cloned().unwrap_or(serde_json::Value::Null))
}

/// Verifies the configured RPC serves `expected_chain_id` and `factory_address` has non-empty bytecode.
pub async fn verify_chain_factory_on_rpc(
    http: &reqwest::Client,
    rpc_url: &str,
    expected_chain_id: u64,
    factory_address: &str,
) -> Result<(), String> {
    let cid_val = json_rpc(http, rpc_url, "eth_chainId", json!([])).await?;
    let got_cid = crate::watcher::parse_hex_u64(cid_val.as_str().unwrap_or("0x0"))?;
    if got_cid != expected_chain_id {
        return Err(format!(
            "RPC eth_chainId mismatch: expected {expected_chain_id}, got {got_cid}"
        ));
    }

    let code_val = json_rpc(http, rpc_url, "eth_getCode", json!([factory_address, "latest"])).await?;
    let code = code_val.as_str().unwrap_or("0x").trim().to_lowercase();
    if code == "0x" || code == "0x0" || code.len() <= 2 {
        return Err(format!(
            "SweepFactory {factory_address} has no deployed bytecode on chain {expected_chain_id}"
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[test]
    fn test_p0_6_startup_integrity_seal() {
        // 1. Stale hash rejected with plain-English upgrade error.
        let stale = "0xde35543700000000000000000000000000000000000000000000000000000000";
        let err = load_init_code_hash_strict(Some(stale.to_string())).unwrap_err();
        assert!(err.contains("stale or invalid INIT_CODE_HASH"), "unexpected err: {err}");
        assert!(err.contains(VERIFIED_INIT_CODE_HASH), "upgrade msg must name expected hash: {err}");

        // 2. Malformed hash rejected.
        assert!(load_init_code_hash_strict(Some("not-a-hash".to_string())).is_err());

        // 3. Valid hash passes and matches golden CREATE2 vector.
        let ok = load_init_code_hash_strict(Some(VERIFIED_INIT_CODE_HASH.to_string())).unwrap();
        assert!(verify_golden_prediction_vector(&ok).is_ok());

        // 4. Corrupted hash fails golden prediction vector check.
        let bad = [0x11u8; 32];
        assert!(verify_golden_prediction_vector(&bad).is_err());

        // 5. Unproven chain blocked from invoice creation.
        let mut map = HashMap::new();
        map.insert(84532u64, ChainIntegrityStatus { chain_id: 84532, verified: false, error: Some("RPC missing".into()) });
        assert!(is_chain_proven(&map, 84532).is_err());
        assert!(is_chain_proven(&map, 8453).is_err());
        map.insert(84532u64, ChainIntegrityStatus { chain_id: 84532, verified: true, error: None });
        assert!(is_chain_proven(&map, 84532).is_ok());

        // 6. Live mock RPC preflight: wrong chainId rejected, empty bytecode rejected, valid accepted.
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            tokio::spawn(async move {
                // Case A: wrong chainId (1 != 84532)
                // Case B: right chainId (84532) + empty bytecode ("0x")
                // Case C: right chainId (84532) + non-empty bytecode
                let responses = vec![
                    json!({ "jsonrpc": "2.0", "id": 1, "result": "0x1" }),
                    json!({ "jsonrpc": "2.0", "id": 1, "result": "0x14a34" }),
                    json!({ "jsonrpc": "2.0", "id": 1, "result": "0x" }),
                    json!({ "jsonrpc": "2.0", "id": 1, "result": "0x14a34" }),
                    json!({ "jsonrpc": "2.0", "id": 1, "result": "0x6080604052" }),
                ];
                for result in responses {
                    let (mut sock, _) = listener.accept().await.unwrap();
                    let mut buf = [0u8; 4096];
                    let _ = sock.read(&mut buf).await.unwrap();
                    let body = result.to_string();
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                }
            });

            let http = reqwest::Client::new();
            let url = format!("http://{addr}");
            let fac = "0x1000000000000000000000000000000000000001";

            let e_cid = verify_chain_factory_on_rpc(&http, &url, 84532, fac).await.unwrap_err();
            assert!(e_cid.contains("eth_chainId mismatch"), "unexpected: {e_cid}");

            let e_code = verify_chain_factory_on_rpc(&http, &url, 84532, fac).await.unwrap_err();
            assert!(e_code.contains("no deployed bytecode"), "unexpected: {e_code}");

            assert!(verify_chain_factory_on_rpc(&http, &url, 84532, fac).await.is_ok());
        });
    }
}
