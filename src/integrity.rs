//! Startup integrity seal (P0-6, C11.E5).
//!
//! Validates pinned `INIT_CODE_HASH`, reproduces the cross-repo golden CREATE2 vector,
//! and verifies each configured factory's identity via `eth_chainId`, `eth_getCode`, AND
//! immutable getter calls (`INIT_CODE_HASH()`, `pinnedToken()`, `pinnedDecimals()`).
//! CREATE2/address types and the init-code hash pin come from the shared
//! `sweeproute-core` crate at the pinned rev (C12, C21.E5).
//! RPC transport is the single strict typed client in `src/rpc.rs` (C27),
//! and the proof is refreshed in the background so a transient RPC outage
//! at startup cannot block invoice creation until a manual restart.

use std::collections::HashMap;
use std::sync::{Arc, RwLock};
use std::time::Duration;

use serde::Serialize;
use serde_json::json;
use tokio::sync::watch;
use tracing::{info, warn};

use crate::rpc::ChainRpcConfig;
use crate::rpc::{self, RpcError};

use sweeproute_core::constants::{
    BASE_MAINNET_USDC, BASE_SEPOLIA_USDC, BSC_MAINNET_USDT, VERIFIED_INIT_CODE_HASH,
};
use sweeproute_core::evm::Address;
use sweeproute_core::evm::{
    Bytes32, DepositTerms, derive_deposit_address, format_bytes32, format_eip55,
    normalize_order_id, parse_address, parse_bytes32,
};

const SEL_INIT_CODE_HASH: &str = "0x257671f5"; // INIT_CODE_HASH()
const SEL_PINNED_TOKEN: &str = "0x7fe625a8"; // pinnedToken()
const SEL_PINNED_DECIMALS: &str = "0x04f519fa"; // pinnedDecimals()

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChainIntegrityStatus {
    pub chain_id: u64,
    pub verified: bool,
    pub error: Option<String>,
}

pub fn dev_mode_integrity_status(chain_id: u64) -> ChainIntegrityStatus {
    ChainIntegrityStatus {
        chain_id,
        verified: false,
        error: Some("ALLOW_DEV_DEFAULTS=true (integrity unproven in dev mode)".to_string()),
    }
}

/// Typed chain-proof failure (C27.E4). Availability means the proof
/// could not be read right now. Identity means an endpoint answered and
/// the answer did not match the pinned factory, which fails closed.
/// Config means the operator configuration itself is incomplete.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IntegrityError {
    Availability(String),
    Identity(String),
    Config(String),
}

impl std::fmt::Display for IntegrityError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Availability(message) | Self::Identity(message) | Self::Config(message) => {
                f.write_str(message)
            }
        }
    }
}

impl std::error::Error for IntegrityError {}

impl From<RpcError> for IntegrityError {
    fn from(error: RpcError) -> Self {
        if error.is_availability() {
            Self::Availability(error.to_string())
        } else {
            Self::Identity(error.to_string())
        }
    }
}

impl From<String> for IntegrityError {
    fn from(message: String) -> Self {
        Self::Identity(message)
    }
}

/// Shared chain-proof map. The refresh loop writes it and invoice
/// creation reads it, so recovery needs no restart (C27.E4).
pub type ChainIntegrityMap = Arc<RwLock<HashMap<u64, ChainIntegrityStatus>>>;

/// Reads the shared map, recovering the guard if a writer panicked
/// instead of turning a poisoned lock into a node-wide outage.
pub fn read_chain_integrity(
    map: &ChainIntegrityMap,
) -> std::sync::RwLockReadGuard<'_, HashMap<u64, ChainIntegrityStatus>> {
    match map.read() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

fn write_chain_integrity(
    map: &ChainIntegrityMap,
) -> std::sync::RwLockWriteGuard<'_, HashMap<u64, ChainIntegrityStatus>> {
    match map.write() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

/// Expected pinned token and decimals for one chain, shared by startup
/// preflight and background refresh so the two can never drift apart.
pub fn expected_token_decimals(
    chain_id: u64,
    bsc_testnet_usdt: Option<&str>,
) -> (Option<&str>, Option<u8>) {
    match chain_id {
        8453 => (Some(BASE_MAINNET_USDC), Some(6)),
        84532 => (Some(BASE_SEPOLIA_USDC), Some(6)),
        56 => (Some(BSC_MAINNET_USDT), Some(18)),
        97 => (bsc_testnet_usdt, Some(18)),
        728126428 => (Some("0xa614f803b6fd780986a42c78ec9c7f77e6ded13c"), Some(6)), // Tron Mainnet USDT (converted from base58)
        3428011674 => (Some("0xa614f803b6fd780986a42c78ec9c7f77e6ded13c"), Some(6)), // Tron Nile Testnet USDT (converted from base58)
        _ => (None, None),
    }
}

/// Applies one refresh result to the previous proof state (C27.E4).
/// A fresh success proves the chain. A pure availability outage keeps
/// a previously verified proof, because an unreachable RPC is not
/// evidence that the factory changed. A semantic identity mismatch or
/// a config failure downgrades the chain to unproven, fail closed.
pub fn apply_refresh_result(
    previous: &ChainIntegrityStatus,
    result: Result<(), IntegrityError>,
) -> ChainIntegrityStatus {
    match result {
        Ok(()) => ChainIntegrityStatus {
            chain_id: previous.chain_id,
            verified: true,
            error: None,
        },
        Err(IntegrityError::Availability(message)) if previous.verified => ChainIntegrityStatus {
            chain_id: previous.chain_id,
            verified: true,
            error: Some(format!(
                "RPC unavailable during proof refresh; keeping last verified proof: {message}"
            )),
        },
        Err(error) => ChainIntegrityStatus {
            chain_id: previous.chain_id,
            verified: false,
            error: Some(error.to_string()),
        },
    }
}

/// Delay before the next refresh. While any chain is unproven the node
/// retries within thirty seconds so recovery is prompt. Once every
/// chain is proven it waits for the configured interval.
pub fn next_refresh_delay_secs(any_unproven: bool, configured_secs: u64) -> u64 {
    let configured = configured_secs.clamp(30, 3600);
    if any_unproven {
        configured.min(30)
    } else {
        configured
    }
}

/// Background chain-proof refresh loop (C27.E4). It never runs in dev
/// mode, where integrity must never be reported as proven.
#[allow(clippy::too_many_arguments)]
pub async fn run_chain_proof_refresh_loop(
    http: reqwest::Client,
    chain_integrity: ChainIntegrityMap,
    factories: HashMap<u64, Address>,
    chain_rpcs: HashMap<u64, ChainRpcConfig>,
    init_code_hash: Bytes32,
    bsc_testnet_usdt: Option<String>,
    configured_secs: u64,
    mut shutdown: watch::Receiver<bool>,
) {
    info!(configured_secs, "chain proof refresh worker started (C27)");
    loop {
        let any_unproven = read_chain_integrity(&chain_integrity)
            .values()
            .any(|status| !status.verified);
        let delay = next_refresh_delay_secs(any_unproven, configured_secs);
        tokio::select! {
            () = tokio::time::sleep(Duration::from_secs(delay)) => {}
            _ = shutdown.changed() => {
                if *shutdown.borrow() {
                    info!("chain proof refresh worker stopped");
                    return;
                }
                continue;
            }
        }
        for (&chain_id, factory) in &factories {
            let previous = read_chain_integrity(&chain_integrity)
                .get(&chain_id)
                .cloned()
                .unwrap_or(ChainIntegrityStatus {
                    chain_id,
                    verified: false,
                    error: Some("no startup integrity record".to_string()),
                });
            let (expected_token, expected_decimals) =
                expected_token_decimals(chain_id, bsc_testnet_usdt.as_deref());
            let result = match chain_rpcs.get(&chain_id) {
                Some(rpc_cfg) => {
                    verify_chain_factory_on_rpc(
                        &http,
                        &rpc_cfg.rpc_urls,
                        chain_id,
                        &format_eip55(factory),
                        &init_code_hash,
                        expected_token,
                        expected_decimals,
                    )
                    .await
                }
                None => Err(IntegrityError::Config(
                    "RPC not configured; chain integrity unproven".to_string(),
                )),
            };
            let next = apply_refresh_result(&previous, result);
            if next.verified != previous.verified {
                if next.verified {
                    info!(chain_id, "chain integrity proof recovered without restart");
                } else {
                    warn!(
                        chain_id,
                        error = next.error.as_deref().unwrap_or("proof refresh failed"),
                        "chain integrity proof downgraded to unproven"
                    );
                }
            }
            write_chain_integrity(&chain_integrity).insert(chain_id, next);
        }
    }
}

/// Strictly validates `INIT_CODE_HASH` against the proven bytecode hash and golden CREATE2 vector.
/// Refuses stale/mismatched hashes even when `ALLOW_DEV_DEFAULTS=true` with a plain-English upgrade error.
pub fn load_init_code_hash_strict(raw: Option<String>) -> Result<Bytes32, String> {
    let supplied = raw
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| VERIFIED_INIT_CODE_HASH.to_string());
    let hash = parse_bytes32(&supplied).map_err(|e| {
        format!(
            "stale or invalid INIT_CODE_HASH ({supplied}): {e}. Remove INIT_CODE_HASH from .env or update it to {VERIFIED_INIT_CODE_HASH}."
        )
    })?;
    let expected = parse_bytes32(VERIFIED_INIT_CODE_HASH).map_err(|e| e.to_string())?;
    if hash != expected {
        return Err(format!(
            "stale or invalid INIT_CODE_HASH: got {supplied}, expected {VERIFIED_INIT_CODE_HASH}. Update your .env before starting to avoid unsweepable deposit addresses."
        ));
    }
    verify_golden_prediction_vector(&hash)?;
    Ok(hash)
}

/// Verifies `init_code_hash` reproduces the pinned cross-repo golden CREATE2 salt and address.
pub fn verify_golden_prediction_vector(init_code_hash: &Bytes32) -> Result<(), String> {
    let factory =
        parse_address("0x1d1499e622D69689cdf9004d05Ec547d650Ff211").map_err(|e| e.to_string())?;
    let token =
        parse_address("0xa0Cb889707d426A7A386870A03bc70d1b0697598").map_err(|e| e.to_string())?;
    let terms = DepositTerms {
        recipient: parse_address("0x000000000000000000000000000000000000A001")
            .map_err(|e| e.to_string())?,
        operator_collector: parse_address("0x00000000000000000000000000000000000009E2")
            .map_err(|e| e.to_string())?,
        order_id: normalize_order_id("golden-order-1").map_err(|e| e.to_string())?,
        token,
        expected_decimals: 6,
        flat_fee_usd_micros: 1_000_000,
        platform_fee_bps: 100,
        operator_fee_bps: 200,
        min_gross_amount: 50_000_000,
    };
    let (salt, dep) = derive_deposit_address(8453, &factory, init_code_hash, &terms);
    let got_salt = format_bytes32(&salt);
    let expected_salt = "0x545cb0d85983f3ccbbac5736bf40fd8b61c46400a8399acedcb56044105cdfa5";
    let got_dep = format_eip55(&dep);
    let expected_dep = "0xd236E1DC5e7Af453357ba92711b7f58C319b909E";
    if got_salt != expected_salt || got_dep != expected_dep {
        return Err(format!(
            "golden CREATE2 vector mismatch: salt={got_salt} (expected {expected_salt}), addr={got_dep} (expected {expected_dep})"
        ));
    }
    Ok(())
}

/// Returns true only when `chain_id` passed real on-chain integrity verification (never lies in dev mode).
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

fn decode_abi_word_32(hex_val: &str, label: &str) -> Result<[u8; 32], String> {
    let clean = hex_val
        .trim()
        .strip_prefix("0x")
        .or_else(|| hex_val.trim().strip_prefix("0X"))
        .unwrap_or(hex_val.trim());
    if clean.len() != 64 {
        return Err(format!(
            "{label} returned invalid ABI word length: {}",
            clean.len()
        ));
    }
    let bytes = hex::decode(clean).map_err(|e| format!("{label} returned invalid hex: {e}"))?;
    let mut out = [0u8; 32];
    out.copy_from_slice(&bytes);
    Ok(out)
}

/// Verifies RPC `chainId`, non-empty factory bytecode, AND immutable
/// SweepFactory identity getters (`INIT_CODE_HASH()`, `pinnedToken()`,
/// `pinnedDecimals()`) so arbitrary contracts are rejected. The whole
/// getter sequence stays pinned to one endpoint and is retried on the
/// next endpoint only on availability failure, so a semantic identity
/// answer is never shopped to another endpoint (C27.E2/E3).
#[allow(clippy::too_many_arguments)]
pub async fn verify_chain_factory_on_rpc(
    http: &reqwest::Client,
    rpc_urls: &[String],
    expected_chain_id: u64,
    factory_address: &str,
    expected_init_code_hash: &Bytes32,
    expected_token: Option<&str>,
    expected_decimals: Option<u8>,
) -> Result<(), IntegrityError> {
    let expected_token = expected_token.ok_or_else(|| {
        IntegrityError::Config("expected factory pinned token is not configured".to_string())
    })?;
    let expected_decimals = expected_decimals.ok_or_else(|| {
        IntegrityError::Config("expected factory pinned decimals are not configured".to_string())
    })?;
    if rpc_urls.is_empty() {
        return Err(IntegrityError::Availability(
            "RPC not configured; chain integrity unproven".to_string(),
        ));
    }
    let mut last_error = None;
    for rpc_url in rpc_urls {
        match verify_chain_factory_on_endpoint(
            http,
            rpc_url,
            expected_chain_id,
            factory_address,
            expected_init_code_hash,
            expected_token,
            expected_decimals,
        )
        .await
        {
            Ok(()) => return Ok(()),
            Err(error @ IntegrityError::Availability(_)) => last_error = Some(error),
            Err(error) => return Err(error),
        }
    }
    Err(last_error.unwrap_or_else(|| {
        IntegrityError::Availability("RPC not configured; chain integrity unproven".to_string())
    }))
}

#[allow(clippy::too_many_arguments)]
async fn verify_chain_factory_on_endpoint(
    http: &reqwest::Client,
    rpc_url: &str,
    expected_chain_id: u64,
    factory_address: &str,
    expected_init_code_hash: &Bytes32,
    expected_token: &str,
    expected_decimals: u8,
) -> Result<(), IntegrityError> {
    let cid_val = rpc::call_single(http, rpc_url, "eth_chainId", json!([])).await?;
    let cid = cid_val
        .as_str()
        .ok_or_else(|| "eth_chainId returned a non-string result".to_string())?;
    let got_cid = crate::rpc::parse_hex_u64(cid)?;
    if got_cid != expected_chain_id {
        return Err(IntegrityError::Identity(format!(
            "RPC eth_chainId mismatch: expected {expected_chain_id}, got {got_cid}"
        )));
    }

    let code_val = rpc::call_single(
        http,
        rpc_url,
        "eth_getCode",
        json!([factory_address, "latest"]),
    )
    .await?;
    let code = code_val
        .as_str()
        .ok_or_else(|| "eth_getCode returned a non-string result".to_string())?
        .trim();
    let code = code
        .strip_prefix("0x")
        .or_else(|| code.strip_prefix("0X"))
        .ok_or_else(|| "eth_getCode returned malformed bytecode".to_string())?;
    if code.is_empty() {
        return Err(IntegrityError::Identity(format!(
            "SweepFactory {factory_address} has no deployed bytecode on chain {expected_chain_id}"
        )));
    }
    if code.len() % 2 != 0 || hex::decode(code).is_err() {
        return Err(IntegrityError::Identity(format!(
            "SweepFactory {factory_address} returned malformed bytecode on chain {expected_chain_id}"
        )));
    }

    // 1. Verify INIT_CODE_HASH() getter matches pinned hash (rejects arbitrary non-factory contracts).
    let ih_val = rpc::call_single(
        http,
        rpc_url,
        "eth_call",
        json!([{ "to": factory_address, "data": SEL_INIT_CODE_HASH }, "latest"]),
    )
    .await?;
    let got_ih = decode_abi_word_32(ih_val.as_str().unwrap_or("0x"), "INIT_CODE_HASH()")?;
    if got_ih.as_slice() != expected_init_code_hash.as_slice() {
        return Err(IntegrityError::Identity(format!(
            "factory identity mismatch: INIT_CODE_HASH() returned 0x{}, expected 0x{}",
            hex::encode(got_ih),
            hex::encode(expected_init_code_hash.as_slice())
        )));
    }

    // 2. Verify pinnedToken() matches the configured chain token.
    let tok_val = rpc::call_single(
        http,
        rpc_url,
        "eth_call",
        json!([{ "to": factory_address, "data": SEL_PINNED_TOKEN }, "latest"]),
    )
    .await?;
    let word = decode_abi_word_32(tok_val.as_str().unwrap_or("0x"), "pinnedToken()")?;
    if word[..12].iter().any(|&b| b != 0) {
        return Err(IntegrityError::Identity(
            "factory pinnedToken() returned non-canonical address word".to_string(),
        ));
    }
    let mut got_tok = [0u8; 20];
    got_tok.copy_from_slice(&word[12..32]);
    let exp_bytes = parse_address(expected_token).map_err(|e| e.to_string())?;
    if got_tok.as_slice() != exp_bytes.as_slice() {
        return Err(IntegrityError::Identity(format!(
            "factory pinnedToken() mismatch: got 0x{}, expected {expected_token}",
            hex::encode(got_tok)
        )));
    }

    // 3. Verify pinnedDecimals() matches expected token decimals.
    let dec_val = rpc::call_single(
        http,
        rpc_url,
        "eth_call",
        json!([{ "to": factory_address, "data": SEL_PINNED_DECIMALS }, "latest"]),
    )
    .await?;
    let word = decode_abi_word_32(dec_val.as_str().unwrap_or("0x"), "pinnedDecimals()")?;
    let got_dec = word[31];
    if word[..31].iter().any(|&b| b != 0) || got_dec != expected_decimals {
        return Err(IntegrityError::Identity(format!(
            "factory pinnedDecimals() mismatch: got {got_dec}, expected {expected_decimals}"
        )));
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
        assert!(
            err.contains("stale or invalid INIT_CODE_HASH"),
            "unexpected err: {err}"
        );
        assert!(
            err.contains(VERIFIED_INIT_CODE_HASH),
            "upgrade msg must name expected hash: {err}"
        );

        // 2. Malformed hash rejected.
        assert!(load_init_code_hash_strict(Some("not-a-hash".to_string())).is_err());

        // 3. Valid hash passes and matches golden CREATE2 vector.
        let ok = load_init_code_hash_strict(Some(VERIFIED_INIT_CODE_HASH.to_string())).unwrap();
        assert!(verify_golden_prediction_vector(&ok).is_ok());
        assert!(verify_golden_prediction_vector(&[0x11u8; 32]).is_err());

        // 4. Unproven / dev-mode chain is never reported verified.
        let mut map = HashMap::new();
        map.insert(
            84532u64,
            ChainIntegrityStatus {
                chain_id: 84532,
                verified: false,
                error: Some("RPC missing".into()),
            },
        );
        assert!(is_chain_proven(&map, 84532).is_err());
        assert!(is_chain_proven(&map, 8453).is_err());
        let dev_status = dev_mode_integrity_status(84532);
        assert!(!dev_status.verified);
        assert!(dev_status.error.as_deref().unwrap().contains("dev mode"));
        map.insert(84532, dev_status);
        assert!(is_chain_proven(&map, 84532).is_err());
        map.insert(
            84532u64,
            ChainIntegrityStatus {
                chain_id: 84532,
                verified: true,
                error: None,
            },
        );
        assert!(is_chain_proven(&map, 84532).is_ok());

        // 5. Mock RPC preflight tests reject wrong chainId, empty/malformed bytecode, wrong
        //    getters, and mismatched JSON-RPC ids; a valid factory identity is accepted.
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            let ok_hash_word = VERIFIED_INIT_CODE_HASH.to_string();
            let bad_hash_word = format!("0x{}", "22".repeat(32));
            let tok_word = "0x000000000000000000000000036cbd53842c5426634e7929541ec2318f3dcf7e".to_string();
            let bad_tok_word =
                "0x0000000000000000000000000000000000000000000000000000000000000001".to_string();
            let dec_ok = format!("0x{:064x}", 6u64);
            let dec_bad = format!("0x{:064x}", 18u64);
            tokio::spawn(async move {
                let responses = vec![
                    // Case A: wrong chainId
                    json!({ "jsonrpc": "2.0", "id": 1, "result": "0x1" }),
                    // Case B: empty bytecode
                    json!({ "jsonrpc": "2.0", "id": 1, "result": "0x14a34" }),
                    json!({ "jsonrpc": "2.0", "id": 1, "result": "0x" }),
                    // Case C: malformed non-hex bytecode
                    json!({ "jsonrpc": "2.0", "id": 1, "result": "0x14a34" }),
                    json!({ "jsonrpc": "2.0", "id": 1, "result": "0xzz" }),
                    // Case D: arbitrary bytecode with WRONG INIT_CODE_HASH()
                    json!({ "jsonrpc": "2.0", "id": 1, "result": "0x14a34" }),
                    json!({ "jsonrpc": "2.0", "id": 1, "result": "0x6080604052" }),
                    json!({ "jsonrpc": "2.0", "id": 1, "result": bad_hash_word }),
                    // Case E: right hash + WRONG pinnedToken()
                    json!({ "jsonrpc": "2.0", "id": 1, "result": "0x14a34" }),
                    json!({ "jsonrpc": "2.0", "id": 1, "result": "0x6080604052" }),
                    json!({ "jsonrpc": "2.0", "id": 1, "result": ok_hash_word }),
                    json!({ "jsonrpc": "2.0", "id": 1, "result": bad_tok_word }),
                    // Case F: right hash + right token + WRONG pinnedDecimals()
                    json!({ "jsonrpc": "2.0", "id": 1, "result": "0x14a34" }),
                    json!({ "jsonrpc": "2.0", "id": 1, "result": "0x6080604052" }),
                    json!({ "jsonrpc": "2.0", "id": 1, "result": ok_hash_word }),
                    json!({ "jsonrpc": "2.0", "id": 1, "result": tok_word }),
                    json!({ "jsonrpc": "2.0", "id": 1, "result": dec_bad }),
                    // Case G: valid factory identity
                    json!({ "jsonrpc": "2.0", "id": 1, "result": "0x14a34" }),
                    json!({ "jsonrpc": "2.0", "id": 1, "result": "0x6080604052" }),
                    json!({ "jsonrpc": "2.0", "id": 1, "result": ok_hash_word }),
                    json!({ "jsonrpc": "2.0", "id": 1, "result": tok_word }),
                    json!({ "jsonrpc": "2.0", "id": 1, "result": dec_ok }),
                    // Case H: mismatched JSON-RPC response id
                    json!({ "jsonrpc": "2.0", "id": 2, "result": "0x14a34" }),
                ]
                .into_iter()
                .map(|body| (200, body))
                .chain(std::iter::once((
                    503,
                    json!({ "jsonrpc": "2.0", "id": 1, "result": "0x14a34" }),
                )))
                .collect::<Vec<_>>();
                for (status, result) in responses {
                    let (mut sock, _) = listener.accept().await.unwrap();
                    let mut buf = [0u8; 4096];
                    let _ = sock.read(&mut buf).await.unwrap();
                    let body = result.to_string();
                    let resp = format!(
                        "HTTP/1.1 {status} RPC Mock\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                }
            });

            let http = reqwest::Client::new();
            let url = format!("http://{addr}");
            let fac = "0x1000000000000000000000000000000000000001";
            let tok = Some("0x036CbD53842c5426634e7929541eC2318f3dCF7e");

            assert!(verify_chain_factory_on_rpc(&http, std::slice::from_ref(&url), 84532, fac, &ok, tok, Some(6)).await.unwrap_err().to_string().contains("eth_chainId mismatch"));
            assert!(verify_chain_factory_on_rpc(&http, std::slice::from_ref(&url), 84532, fac, &ok, tok, Some(6)).await.unwrap_err().to_string().contains("no deployed bytecode"));
            assert!(verify_chain_factory_on_rpc(&http, std::slice::from_ref(&url), 84532, fac, &ok, tok, Some(6)).await.unwrap_err().to_string().contains("malformed bytecode"));
            assert!(verify_chain_factory_on_rpc(&http, std::slice::from_ref(&url), 84532, fac, &ok, tok, Some(6)).await.unwrap_err().to_string().contains("factory identity mismatch"));
            assert!(verify_chain_factory_on_rpc(&http, std::slice::from_ref(&url), 84532, fac, &ok, tok, Some(6)).await.unwrap_err().to_string().contains("pinnedToken() mismatch"));
            assert!(verify_chain_factory_on_rpc(&http, std::slice::from_ref(&url), 84532, fac, &ok, tok, Some(6)).await.unwrap_err().to_string().contains("pinnedDecimals() mismatch"));
            assert!(verify_chain_factory_on_rpc(&http, std::slice::from_ref(&url), 84532, fac, &ok, tok, Some(6)).await.is_ok());
            assert!(verify_chain_factory_on_rpc(&http, std::slice::from_ref(&url), 84532, fac, &ok, tok, Some(6)).await.unwrap_err().to_string().contains("response id mismatch"));
            assert!(verify_chain_factory_on_rpc(&http, std::slice::from_ref(&url), 84532, fac, &ok, tok, Some(6)).await.unwrap_err().to_string().contains("RPC HTTP error (eth_chainId): 503"));
            assert!(verify_chain_factory_on_rpc(&http, std::slice::from_ref(&url), 84532, fac, &ok, None, Some(6)).await.unwrap_err().to_string().contains("pinned token is not configured"));
        });
    }

    #[test]
    fn c27_chain_proof_refresh_recovers_and_downgrades() {
        let unproven = ChainIntegrityStatus {
            chain_id: 84532,
            verified: false,
            error: Some("RPC unavailable at startup".to_string()),
        };
        // Recovery without a restart.
        let recovered = apply_refresh_result(&unproven, Ok(()));
        assert!(recovered.verified);
        assert!(recovered.error.is_none());
        // Still unavailable: stays unproven with the fresh error.
        let still = apply_refresh_result(
            &unproven,
            Err(IntegrityError::Availability(
                "RPC HTTP error: 503".to_string(),
            )),
        );
        assert!(!still.verified);
        assert!(still.error.unwrap().contains("503"));
        // Proven chain through a pure outage keeps its last proof.
        let kept = apply_refresh_result(
            &recovered,
            Err(IntegrityError::Availability(
                "RPC HTTP error: 503".to_string(),
            )),
        );
        assert!(kept.verified);
        assert!(kept.error.unwrap().contains("keeping last verified proof"));
        // Semantic identity mismatch downgrades fail closed.
        let downgraded = apply_refresh_result(
            &recovered,
            Err(IntegrityError::Identity(
                "factory identity mismatch".to_string(),
            )),
        );
        assert!(!downgraded.verified);
        // Config failure also downgrades fail closed.
        let config = apply_refresh_result(
            &recovered,
            Err(IntegrityError::Config("RPC not configured".to_string())),
        );
        assert!(!config.verified);
    }

    #[test]
    fn c27_chain_proof_refresh_delay_is_bounded() {
        assert_eq!(next_refresh_delay_secs(true, 300), 30);
        assert_eq!(next_refresh_delay_secs(true, 10), 30);
        assert_eq!(next_refresh_delay_secs(false, 300), 300);
        assert_eq!(next_refresh_delay_secs(false, 10), 30);
        assert_eq!(next_refresh_delay_secs(false, 99_999), 3600);
    }
}
