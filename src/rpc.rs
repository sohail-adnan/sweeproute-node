//! Single strict typed JSON-RPC client for every node chain read (C27).
//!
//! This module replaces the four hand-rolled copies that used to live in
//! the watcher, the sweeper, the integrity seal, and the escrow read path.
//! Those copies disagreed about safety checks: only the integrity copy
//! verified the HTTP status, the `jsonrpc` version, and the response id,
//! while the sweeper copy silently turned a missing `result` into `null`.
//! Now every path fails closed on the same strict envelope, and an
//! explicit `result: null` stays valid so a not-yet-mined transaction is
//! never confused with a malformed answer.
//!
//! Failover is outage-only. A semantic answer from an endpoint (an RPC
//! `error` object, a malformed envelope, a wrong chain, or a factory
//! identity mismatch) is terminal and is never shopped to another
//! endpoint for a different answer. Only availability failures (transport
//! error, timeout, HTTP 408, HTTP 429, or HTTP 5xx) move to the next
//! configured endpoint, and that endpoint must first prove the expected
//! `eth_chainId` before it serves any other call.

use std::{collections::HashMap, fmt};

use serde_json::{json, Value};

/// Maximum RPC endpoints kept per chain, so worst-case failover latency
/// stays bounded by four client timeouts instead of growing with config.
pub const MAX_RPC_ENDPOINTS: usize = 4;

/// Per-chain RPC configuration. Core chain config, not watcher code:
/// integrity, sweeper, escrow and the API all read it even when the
/// watcher module is compiled out.
#[derive(Debug, Clone)]
pub struct ChainRpcConfig {
    pub chain_id: u64,
    pub rpc_urls: Vec<String>,
    pub confirmations: u64,
    pub max_block_span: u64,
}

pub fn load_chain_rpcs() -> HashMap<u64, ChainRpcConfig> {
    let mut map = HashMap::new();
    for (chain_id, url_var, conf_var, default_conf) in [
        (8453u64, "BASE_RPC_URL", "BASE_CONFIRMATIONS", 6u64),
        (
            84532u64,
            "BASE_SEPOLIA_RPC_URL",
            "BASE_SEPOLIA_CONFIRMATIONS",
            2u64,
        ),
        (56u64, "BSC_RPC_URL", "BSC_CONFIRMATIONS", 12u64),
        (
            97u64,
            "BSC_TESTNET_RPC_URL",
            "BSC_TESTNET_CONFIRMATIONS",
            3u64,
        ),
    ] {
        // RPC URLs may embed API keys: `<VAR>_REF=secret://file/...`
        // (or a reference value) resolves through the encrypted secret
        // provider. A reference that cannot be resolved fails closed
        // for that chain: no RPC, integrity unproven, invoices blocked.
        let raw_urls = match crate::secrets::env_secret_or_plain(url_var) {
            Ok(value) => value,
            Err(error) => {
                tracing::warn!(chain_id, error = %error, "RPC secret reference unresolved; chain disabled (fail-closed)");
                None
            }
        };
        if let Some(raw_urls) = raw_urls {
            let rpc_urls = parse_rpc_urls(&raw_urls);
            if !rpc_urls.is_empty() {
                let confirmations = crate::env_number_or(conf_var, default_conf).max(1);
                map.insert(
                    chain_id,
                    ChainRpcConfig {
                        chain_id,
                        rpc_urls,
                        confirmations,
                        max_block_span: 1000,
                    },
                );
            }
        }
    }
    map
}

/// Typed JSON-RPC failure. The availability-versus-semantic split is the
/// whole point: callers fail over and keep last proofs only on
/// availability failures, and fail closed on semantic answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RpcError {
    /// No endpoint was configured for the call.
    NoEndpoints { method: String },
    /// The request never produced an HTTP response (connect, timeout, TLS).
    Transport { method: String, message: String },
    /// The endpoint answered with a non-success HTTP status.
    Http { method: String, status: u16 },
    /// The HTTP body was not valid JSON.
    Decode { method: String, message: String },
    /// The `jsonrpc` field was not exactly `2.0`.
    Version { method: String },
    /// The response `id` did not match the request id.
    IdMismatch { method: String },
    /// The endpoint returned a JSON-RPC `error` object.
    Rpc { method: String, error: Value },
    /// The response had no `result` key at all.
    MissingResult { method: String },
    /// A failover endpoint proved a different chain than expected.
    ChainMismatch { expected: u64, got: u64 },
}

impl RpcError {
    /// True only for outage-style failures where trying the next
    /// endpoint, or keeping a previously verified proof, is safe.
    pub fn is_availability(&self) -> bool {
        match self {
            Self::Transport { .. } | Self::NoEndpoints { .. } => true,
            Self::Http { status, .. } => *status == 408 || *status == 429 || *status >= 500,
            Self::Decode { .. }
            | Self::Version { .. }
            | Self::IdMismatch { .. }
            | Self::Rpc { .. }
            | Self::MissingResult { .. }
            | Self::ChainMismatch { .. } => false,
        }
    }
}

impl fmt::Display for RpcError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoEndpoints { method } => {
                write!(f, "RPC not configured for ({method})")
            }
            Self::Transport { method, message } => {
                write!(f, "RPC transport error ({method}): {message}")
            }
            Self::Http { method, status } => {
                write!(f, "RPC HTTP error ({method}): {status}")
            }
            Self::Decode { method, message } => {
                write!(f, "RPC JSON error ({method}): {message}")
            }
            Self::Version { method } => {
                write!(f, "RPC response version invalid ({method})")
            }
            Self::IdMismatch { method } => {
                write!(f, "RPC response id mismatch ({method})")
            }
            Self::Rpc { method, error } => {
                write!(f, "RPC error ({method}): {error}")
            }
            Self::MissingResult { method } => {
                write!(f, "RPC response missing result ({method})")
            }
            Self::ChainMismatch { expected, got } => {
                write!(
                    f,
                    "RPC eth_chainId mismatch: expected {expected}, got {got}"
                )
            }
        }
    }
}

impl std::error::Error for RpcError {}

/// Parses a chain RPC environment value into an ordered endpoint list.
/// A single URL keeps working unchanged, duplicates are dropped, and at
/// most [`MAX_RPC_ENDPOINTS`] endpoints are kept.
pub fn parse_rpc_urls(raw: &str) -> Vec<String> {
    let mut urls: Vec<String> = Vec::new();
    for part in raw.split(',') {
        let url = part.trim();
        if !url.is_empty() && !urls.iter().any(|kept| kept == url) {
            urls.push(url.to_string());
        }
        if urls.len() == MAX_RPC_ENDPOINTS {
            break;
        }
    }
    urls
}

fn strip_hex_prefix(s: &str) -> &str {
    let trimmed = s.trim();
    trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))
        .unwrap_or(trimmed)
}

/// Parses a `0x`-prefixed hex quantity into `u64`. An empty quantity is
/// zero, matching the watcher behaviour this helper was moved from.
pub fn parse_hex_u64(s: &str) -> Result<u64, String> {
    let h = strip_hex_prefix(s);
    if h.is_empty() {
        return Ok(0);
    }
    u64::from_str_radix(h, 16).map_err(|e| format!("invalid hex u64 '{s}': {e}"))
}

/// Parses a `0x`-prefixed hex quantity into `u128`, refusing values that
/// overflow `u128` instead of truncating money amounts.
pub fn parse_hex_u128(s: &str) -> Result<u128, String> {
    let h = strip_hex_prefix(s);
    let trimmed = h.trim_start_matches('0');
    if trimmed.is_empty() {
        return Ok(0);
    }
    if trimmed.len() > 32 {
        return Err(format!("uint256 overflows u128: {s}"));
    }
    u128::from_str_radix(trimmed, 16).map_err(|e| format!("invalid hex u128 '{s}': {e}"))
}

pub fn address_to_topic(addr_hex: &str) -> String {
    let clean = addr_hex
        .trim()
        .strip_prefix("0x")
        .or_else(|| addr_hex.trim().strip_prefix("0X"))
        .unwrap_or(addr_hex.trim())
        .to_lowercase();
    format!("0x{clean:0>64}")
}

/// One strict JSON-RPC call pinned to a single endpoint. Multi-call
/// proofs use this directly so their answers never mix two endpoints.
pub async fn call_single(
    http: &reqwest::Client,
    url: &str,
    method: &str,
    params: Value,
) -> Result<Value, RpcError> {
    let resp = http
        .post(url)
        .json(&json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params }))
        .send()
        .await
        .map_err(|e| RpcError::Transport {
            method: method.to_string(),
            message: e.without_url().to_string(),
        })?;
    if !resp.status().is_success() {
        return Err(RpcError::Http {
            method: method.to_string(),
            status: resp.status().as_u16(),
        });
    }
    let val: Value = resp.json().await.map_err(|e| RpcError::Decode {
        method: method.to_string(),
        message: e.without_url().to_string(),
    })?;
    if val.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        return Err(RpcError::Version {
            method: method.to_string(),
        });
    }
    if val.get("id") != Some(&json!(1)) {
        return Err(RpcError::IdMismatch {
            method: method.to_string(),
        });
    }
    if let Some(error) = val.get("error") {
        return Err(RpcError::Rpc {
            method: method.to_string(),
            error: error.clone(),
        });
    }
    val.get("result")
        .cloned()
        .ok_or_else(|| RpcError::MissingResult {
            method: method.to_string(),
        })
}

/// Verifies that one endpoint serves the expected chain.
pub async fn verify_chain_id_single(
    http: &reqwest::Client,
    url: &str,
    expected_chain_id: u64,
) -> Result<(), RpcError> {
    let result = call_single(http, url, "eth_chainId", json!([])).await?;
    let got = result
        .as_str()
        .ok_or_else(|| RpcError::MissingResult {
            method: "eth_chainId".to_string(),
        })
        .and_then(|hex| {
            parse_hex_u64(hex).map_err(|message| RpcError::Decode {
                method: "eth_chainId".to_string(),
                message,
            })
        })?;
    if got != expected_chain_id {
        return Err(RpcError::ChainMismatch {
            expected: expected_chain_id,
            got,
        });
    }
    Ok(())
}

/// One JSON-RPC call with outage-only failover across `urls`.
///
/// The first endpoint is trusted as configured, exactly as before this
/// change, and callers that need chain proof verify it themselves or
/// pass `expected_chain_id`. Before any later endpoint serves a call
/// other than `eth_chainId`, it must prove the expected chain, so a
/// misconfigured backup can never silently serve another chain's data.
pub async fn call(
    http: &reqwest::Client,
    urls: &[String],
    expected_chain_id: Option<u64>,
    method: &str,
    params: Value,
) -> Result<Value, RpcError> {
    if urls.is_empty() {
        return Err(RpcError::NoEndpoints {
            method: method.to_string(),
        });
    }
    let mut last_error = None;
    for (index, url) in urls.iter().enumerate() {
        if index > 0 {
            if let Some(expected) = expected_chain_id {
                if method != "eth_chainId" {
                    match verify_chain_id_single(http, url, expected).await {
                        Ok(()) => {}
                        Err(error) if error.is_availability() => {
                            last_error = Some(error);
                            continue;
                        }
                        Err(error) => return Err(error),
                    }
                }
            }
        }
        match call_single(http, url, method, params.clone()).await {
            Ok(result) => return Ok(result),
            Err(error) if error.is_availability() => last_error = Some(error),
            Err(error) => return Err(error),
        }
    }
    Err(last_error.unwrap_or_else(|| RpcError::NoEndpoints {
        method: method.to_string(),
    }))
}

/// Two-RPC agreement: calls the same method on two endpoints and verifies
/// they return identical results. Used for critical chain proofs where a
/// single endpoint's answer cannot be trusted without cross-validation.
/// Returns availability errors if either endpoint is unavailable; returns
/// semantic errors if endpoints disagree or return malformed answers.
pub async fn call_two_agree(
    http: &reqwest::Client,
    urls: &[String],
    expected_chain_id: Option<u64>,
    method: &str,
    params: Value,
) -> Result<Value, RpcError> {
    if urls.len() < 2 {
        return Err(RpcError::NoEndpoints {
            method: format!("{method} requires at least 2 endpoints for agreement"),
        });
    }

    // Call first endpoint and verify chain if needed
    if let Some(expected) = expected_chain_id {
        if method != "eth_chainId" {
            match verify_chain_id_single(http, &urls[0], expected).await {
                Ok(()) => {}
                Err(error) if error.is_availability() => {
                    return Err(RpcError::Transport {
                        method: format!("{method} (first endpoint unavailable)"),
                        message: error.to_string(),
                    });
                }
                Err(error) => return Err(error),
            }
        }
    }

    let first = match call_single(http, &urls[0], method, params.clone()).await {
        Ok(result) => result,
        Err(error) if error.is_availability() => {
            return Err(RpcError::Transport {
                method: format!("{method} (first endpoint unavailable)"),
                message: error.to_string(),
            });
        }
        Err(error) => return Err(error),
    };

    // Call second endpoint and verify chain if needed
    if let Some(expected) = expected_chain_id {
        if method != "eth_chainId" {
            match verify_chain_id_single(http, &urls[1], expected).await {
                Ok(()) => {}
                Err(error) if error.is_availability() => {
                    return Err(RpcError::Transport {
                        method: format!("{method} (second endpoint unavailable)"),
                        message: error.to_string(),
                    });
                }
                Err(error) => return Err(error),
            }
        }
    }

    let second = match call_single(http, &urls[1], method, params.clone()).await {
        Ok(result) => result,
        Err(error) if error.is_availability() => {
            return Err(RpcError::Transport {
                method: format!("{method} (second endpoint unavailable)"),
                message: error.to_string(),
            });
        }
        Err(error) => return Err(error),
    };

    // Verify agreement between the two endpoints
    if first != second {
        return Err(RpcError::Rpc {
            method: method.to_string(),
            error: json!({
                "code": -32603,
                "message": format!("RPC disagreement between {} and {}: endpoints returned different results", urls[0], urls[1]),
                "first": first,
                "second": second
            }),
        });
    }

    Ok(first)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    /// Spawns a mock RPC server that answers the queued
    /// `(status, body)` responses in order and counts requests.
    async fn spawn_mock(responses: Vec<(u16, Value)>) -> (String, Arc<AtomicUsize>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let hits = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&hits);
        tokio::spawn(async move {
            for (status, body) in responses {
                let Ok((mut sock, _)) = listener.accept().await else {
                    return;
                };
                counter.fetch_add(1, Ordering::SeqCst);
                let mut buf = [0u8; 8192];
                let _ = sock.read(&mut buf).await;
                let text = body.to_string();
                let resp = format!(
                    "HTTP/1.1 {status} Mock\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}",
                    text.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
            }
        });
        (format!("http://{addr}"), hits)
    }

    fn ok_result(result: Value) -> (u16, Value) {
        (200, json!({ "jsonrpc": "2.0", "id": 1, "result": result }))
    }

    #[test]
    fn c27_parse_rpc_urls_back_compat() {
        assert_eq!(
            parse_rpc_urls("https://rpc.example"),
            vec!["https://rpc.example".to_string()]
        );
        assert_eq!(
            parse_rpc_urls(" https://a.example ,https://b.example, https://a.example ,, "),
            vec![
                "https://a.example".to_string(),
                "https://b.example".to_string()
            ]
        );
        assert!(parse_rpc_urls(" , ,").is_empty());
        let many = (0..9)
            .map(|i| format!("https://rpc{i}.example"))
            .collect::<Vec<_>>()
            .join(",");
        assert_eq!(parse_rpc_urls(&many).len(), MAX_RPC_ENDPOINTS);
    }

    #[tokio::test]
    async fn c27_rpc_strict_envelope_fails_closed() {
        let http = reqwest::Client::new();
        let cases: Vec<((u16, Value), &str)> = vec![
            (
                (200, json!({ "jsonrpc": "1.0", "id": 1, "result": "0x1" })),
                "version invalid",
            ),
            (
                (200, json!({ "jsonrpc": "2.0", "id": 2, "result": "0x1" })),
                "id mismatch",
            ),
            (
                (
                    200,
                    json!({ "jsonrpc": "2.0", "id": 1, "error": { "code": -32000 } }),
                ),
                "RPC error",
            ),
            (
                (200, json!({ "jsonrpc": "2.0", "id": 1 })),
                "missing result",
            ),
            (
                (400, json!({ "jsonrpc": "2.0", "id": 1, "result": "0x1" })),
                "HTTP error (eth_chainId): 400",
            ),
        ];
        for (response, expected) in cases {
            let (url, _hits) = spawn_mock(vec![response]).await;
            let error = call_single(&http, &url, "eth_chainId", json!([]))
                .await
                .unwrap_err();
            assert!(
                error.to_string().contains(expected),
                "expected {expected:?} in {error}"
            );
            assert!(
                !error.is_availability(),
                "semantic failure must not fail over: {error}"
            );
        }
    }

    #[tokio::test]
    async fn c27_rpc_explicit_null_result_is_valid() {
        let http = reqwest::Client::new();
        let (url, _hits) = spawn_mock(vec![ok_result(Value::Null)]).await;
        let result = call_single(&http, &url, "eth_getTransactionByHash", json!(["0x00"]))
            .await
            .unwrap();
        assert!(result.is_null());
    }

    #[tokio::test]
    async fn c27_rpc_failover_only_on_availability() {
        let http = reqwest::Client::new();
        // Primary is down with HTTP 503. The backup must prove the chain
        // first and then serves the real call.
        let (primary, primary_hits) = spawn_mock(vec![(503, json!({ "error": "down" }))]).await;
        let (backup, backup_hits) =
            spawn_mock(vec![ok_result(json!("0x14a34")), ok_result(json!("0x69"))]).await;
        let result = call(
            &http,
            &[primary, backup],
            Some(84532),
            "eth_blockNumber",
            json!([]),
        )
        .await
        .unwrap();
        assert_eq!(result, json!("0x69"));
        assert_eq!(primary_hits.load(Ordering::SeqCst), 1);
        assert_eq!(backup_hits.load(Ordering::SeqCst), 2);

        // Every endpoint down: the last availability error is returned
        // and nothing is invented.
        let (down_a, _a) = spawn_mock(vec![(503, json!({}))]).await;
        let (down_b, _b) = spawn_mock(vec![(429, json!({}))]).await;
        let error = call(
            &http,
            &[down_a, down_b],
            Some(84532),
            "eth_blockNumber",
            json!([]),
        )
        .await
        .unwrap_err();
        assert!(error.is_availability(), "{error}");
        assert!(error.to_string().contains("429"), "{error}");
    }

    #[tokio::test]
    async fn c27_rpc_semantic_answer_never_fails_over() {
        let http = reqwest::Client::new();
        let (primary, _p) = spawn_mock(vec![(
            200,
            json!({ "jsonrpc": "2.0", "id": 1, "error": { "code": -32000, "message": "no" } }),
        )])
        .await;
        let (backup, backup_hits) = spawn_mock(vec![ok_result(json!("0x69"))]).await;
        let error = call(
            &http,
            &[primary, backup],
            Some(84532),
            "eth_blockNumber",
            json!([]),
        )
        .await
        .unwrap_err();
        assert!(error.to_string().contains("RPC error"), "{error}");
        assert_eq!(
            backup_hits.load(Ordering::SeqCst),
            0,
            "a semantic answer must never be shopped to the backup"
        );
    }

    #[tokio::test]
    async fn c27_rpc_failover_endpoint_must_prove_chain() {
        let http = reqwest::Client::new();
        let (primary, _p) = spawn_mock(vec![(503, json!({}))]).await;
        // Backup serves the wrong chain, so its block number is refused.
        let (backup, backup_hits) =
            spawn_mock(vec![ok_result(json!("0x1")), ok_result(json!("0x69"))]).await;
        let error = call(
            &http,
            &[primary, backup],
            Some(84532),
            "eth_blockNumber",
            json!([]),
        )
        .await
        .unwrap_err();
        assert_eq!(
            error,
            RpcError::ChainMismatch {
                expected: 84532,
                got: 1
            }
        );
        assert_eq!(backup_hits.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn c27_rpc_transport_error_never_contains_url_secret() {
        let http = reqwest::Client::new();
        let error = call_single(
            &http,
            "http://127.0.0.1:1/SECRET_PATH_MARKER",
            "eth_chainId",
            json!([]),
        )
        .await
        .unwrap_err();
        let msg = match error {
            RpcError::Transport { message, .. } => message,
            other => panic!("expected Transport error, got {other:?}"),
        };
        assert!(
            !msg.contains("SECRET_PATH_MARKER"),
            "message contains secret marker"
        );
        assert!(!msg.contains("127.0.0.1"), "message contains host address");
    }

    #[test]
    fn parse_hex_u64_empty_is_zero_and_prefixes_work() {
        assert_eq!(parse_hex_u64("0x"), Ok(0));
        assert_eq!(parse_hex_u64("0Xff"), Ok(255));
        assert_eq!(parse_hex_u64("10"), Ok(16));
        assert!(parse_hex_u64("zz").is_err());
    }

    #[test]
    fn parse_hex_u128_leading_zeros_and_overflow() {
        assert_eq!(
            parse_hex_u128("0x0000000000000000000000000000000000000001"),
            Ok(1)
        );
        assert_eq!(
            parse_hex_u128("0xffffffffffffffffffffffffffffffff"),
            Ok(u128::MAX)
        );
        assert!(parse_hex_u128("0x1ffffffffffffffffffffffffffffffff").is_err());
        assert_eq!(parse_hex_u128("0x"), Ok(0));
    }

    #[test]
    fn parse_hex_whitespace_and_prefix_combinations() {
        assert_eq!(parse_hex_u64(" 0x10 "), Ok(16));
        assert_eq!(parse_hex_u64(" 0X10 "), Ok(16));
        assert_eq!(parse_hex_u64(" 10 "), Ok(16));
        assert_eq!(parse_hex_u128(" 0x10 "), Ok(16));
        assert_eq!(parse_hex_u128(" 0X10 "), Ok(16));
        assert_eq!(parse_hex_u128(" 10 "), Ok(16));
    }

    #[tokio::test]
    async fn c27_rpc_two_agree_requires_identical_results() {
        let http = reqwest::Client::new();
        // Both endpoints return the same result - should succeed
        // First endpoint: chainId verification, then actual call
        let (url1, _hits1) = spawn_mock(vec![
            ok_result(json!("0x14a34")),  // eth_chainId
            ok_result(json!("0x69")),    // eth_blockNumber
        ])
        .await;
        let (url2, _hits2) = spawn_mock(vec![
            ok_result(json!("0x14a34")),  // eth_chainId
            ok_result(json!("0x69")),    // eth_blockNumber
        ])
        .await;

        let result = call_two_agree(
            &http,
            &[url1.clone(), url2.clone()],
            Some(84532),
            "eth_blockNumber",
            json!([]),
        )
        .await
        .unwrap();
        assert_eq!(result, json!("0x69"));

        // Endpoints return different results - should fail with disagreement
        let (url3, _hits3) = spawn_mock(vec![
            ok_result(json!("0x14a34")),
            ok_result(json!("0x69")),
        ])
        .await;
        let (url4, _hits4) = spawn_mock(vec![
            ok_result(json!("0x14a34")),
            ok_result(json!("0x6a")),
        ])
        .await;

        let error = call_two_agree(
            &http,
            &[url3, url4],
            Some(84532),
            "eth_blockNumber",
            json!([]),
        )
        .await
        .unwrap_err();
        assert!(error.to_string().contains("disagreement"), "{error}");
        assert!(!error.is_availability(), "{error}");

        // First endpoint unavailable - should return availability error
        let (down_a, _a) = spawn_mock(vec![(503, json!({}))]).await;
        let (up_b, _b) = spawn_mock(vec![ok_result(json!("0x14a34")), ok_result(json!("0x69"))]).await;

        let error = call_two_agree(&http, &[down_a, up_b], Some(84532), "eth_blockNumber", json!([]))
            .await
            .unwrap_err();
        assert!(error.is_availability(), "{error}");
        assert!(error.to_string().contains("unavailable"), "{error}");

        // Second endpoint unavailable - should return availability error
        let (up_c, _c) = spawn_mock(vec![ok_result(json!("0x14a34")), ok_result(json!("0x69"))]).await;
        let (down_d, _d) = spawn_mock(vec![(503, json!({}))]).await;

        let error = call_two_agree(&http, &[up_c, down_d], Some(84532), "eth_blockNumber", json!([]))
            .await
            .unwrap_err();
        assert!(error.is_availability(), "{error}");
        assert!(error.to_string().contains("unavailable"), "{error}");

        // Less than 2 endpoints configured - should fail
        let (single, _s) = spawn_mock(vec![ok_result(json!("0x14a34")), ok_result(json!("0x69"))]).await;

        let error =
            call_two_agree(&http, &[single], Some(84532), "eth_blockNumber", json!([]))
                .await
                .unwrap_err();
        assert!(error.to_string().contains("at least 2 endpoints"), "{error}");
    }

    #[tokio::test]
    async fn c27_rpc_two_agree_chain_proof_before_call() {
        let http = reqwest::Client::new();
        // First endpoint serves wrong chain
        let (wrong_chain, _w) = spawn_mock(vec![
            ok_result(json!("0x1")),  // wrong chainId
        ])
        .await;
        let (correct_chain, _c) = spawn_mock(vec![
            ok_result(json!("0x14a34")),
            ok_result(json!("0x69")),
        ])
        .await;

        let error = call_two_agree(&http, &[wrong_chain, correct_chain], Some(84532), "eth_blockNumber", json!([]))
            .await
            .unwrap_err();
        assert!(error.to_string().contains("mismatch"), "{error}");
        assert!(!error.is_availability(), "{error}");
    }
}
