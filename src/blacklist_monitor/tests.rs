//! Pure unit tests for the blacklist monitor's encodings and
//! decision rules. No chain, no database: the calldata and
//! topic construction, the log parsing, the transition rule
//! and the pause scopes. The DB-backed behaviour is proven in
//! `crate::api::blacklist_tests`.

use std::sync::{Arc, Mutex};

use serde_json::json;
use sweeproute_core::evm::{keccak256, parse_address};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use uuid::Uuid;

use super::{
    parse_blacklist_log, pause_scope, scan_events, transition, CheckOutcome, TokenKind, Transition,
};
use crate::db::BlacklistTargetRecord;

fn sample_address() -> sweeproute_core::evm::Address {
    parse_address("0x1111111111111111111111111111111111111111").expect("fixed test address parses")
}

fn target(kind: &str, tenant: Option<Uuid>, project: Option<Uuid>) -> BlacklistTargetRecord {
    BlacklistTargetRecord {
        address: "0x1111111111111111111111111111111111111111".to_string(),
        target_kind: kind.to_string(),
        tenant_id: tenant,
        project_id: project,
    }
}

#[test]
fn c33_usdc_and_usdt_speak_different_interfaces() {
    // The two issuers' spellings differ (Tether capitalises
    // the L in isBlackListed); mixing them up would make every
    // state call revert and the monitor silently blind.
    let usdc = TokenKind::from_symbol("USDC");
    let usdt = TokenKind::from_symbol("USDT");
    assert_eq!(usdc, Some(TokenKind::CircleUsdc));
    assert_eq!(usdt, Some(TokenKind::TetherUsdt));
    assert_eq!(TokenKind::from_symbol("DAI"), None);
    assert_ne!(
        TokenKind::CircleUsdc.state_calldata(&sample_address()),
        TokenKind::TetherUsdt.state_calldata(&sample_address())
    );
    assert_ne!(
        TokenKind::CircleUsdc.event_topic(true),
        TokenKind::TetherUsdt.event_topic(true)
    );
}

#[test]
fn c33_state_calldata_is_selector_plus_padded_address() {
    let address = sample_address();
    for kind in [TokenKind::CircleUsdc, TokenKind::TetherUsdt] {
        let data = kind.state_calldata(&address);
        let bytes = hex::decode(data.strip_prefix("0x").unwrap_or_default()).unwrap_or_default();
        assert_eq!(bytes.len(), 36);
        let signature = match kind {
            TokenKind::CircleUsdc => "isBlacklisted(address)",
            TokenKind::TetherUsdt => "isBlackListed(address)",
        };
        let hash = keccak256(signature.as_bytes());
        assert_eq!(&bytes[..4], &hash[..4]);
        assert!(bytes[4..16].iter().all(|b| *b == 0));
        assert_eq!(&bytes[16..], address.as_slice());
    }
}

#[test]
fn c33_event_topics_are_the_signature_hashes() {
    let cases = [
        (TokenKind::CircleUsdc, true, "Blacklisted(address)"),
        (TokenKind::CircleUsdc, false, "UnBlacklisted(address)"),
        (TokenKind::TetherUsdt, true, "AddedBlackList(address)"),
        (TokenKind::TetherUsdt, false, "RemovedBlackList(address)"),
    ];
    for (kind, added, signature) in cases {
        let expected = format!("0x{}", hex::encode(keccak256(signature.as_bytes())));
        assert_eq!(kind.event_topic(added), expected);
    }
}

#[test]
fn c33_log_parsing_reads_the_listed_address() {
    let kind = TokenKind::TetherUsdt;
    let address_topic = format!(
        "0x{}",
        hex::encode(
            [0u8; 12]
                .into_iter()
                .chain([0x22u8; 20])
                .collect::<Vec<u8>>()
        )
    );
    let log = json!({
        "topics": [kind.event_topic(true), address_topic],
        "blockNumber": "0x2a",
        "logIndex": "0x3",
        "transactionHash": "0xabc",
    });
    let event = parse_blacklist_log(kind, &log);
    assert!(event.is_some());
    if let Some(event) = event {
        assert!(event.blacklisted);
        assert_eq!(event.address, "0x2222222222222222222222222222222222222222");
        assert_eq!(event.block_number, 42);
        assert_eq!(event.log_index, 3);
        assert_eq!(event.tx_hash, "0xabc");
    }
    // The other issuer's event on the same token is not ours.
    let foreign = json!({
        "topics": [TokenKind::CircleUsdc.event_topic(true), address_topic],
        "blockNumber": "0x2a",
        "logIndex": "0x3",
        "transactionHash": "0xabc",
    });
    assert!(parse_blacklist_log(kind, &foreign).is_none());
    // A removal event parses as not blacklisted.
    let removed = json!({
        "topics": [kind.event_topic(false), address_topic],
        "blockNumber": "0x2b",
        "logIndex": "0x0",
        "transactionHash": "0xdef",
    });
    assert_eq!(
        parse_blacklist_log(kind, &removed).map(|e| e.blacklisted),
        Some(false)
    );
}

#[test]
fn c33_transition_rule_alerts_only_on_moves() {
    use CheckOutcome::{Known, Unknown};
    assert_eq!(transition(None, Known(true)), Transition::Detected);
    assert_eq!(transition(Some(false), Known(true)), Transition::Detected);
    assert_eq!(transition(Some(true), Known(true)), Transition::Unchanged);
    assert_eq!(transition(Some(true), Known(false)), Transition::Cleared);
    assert_eq!(transition(Some(false), Known(false)), Transition::Unchanged);
    assert_eq!(transition(None, Known(false)), Transition::Recorded);
    // An unknown check never transitions anything, in either
    // direction: a failed read is not evidence of anything.
    assert_eq!(transition(Some(true), Unknown), Transition::Unchanged);
    assert_eq!(transition(Some(false), Unknown), Transition::Unchanged);
    assert_eq!(transition(None, Unknown), Transition::Unchanged);
}

#[test]
fn c33_pause_scopes_follow_the_party() {
    let tenant = Uuid::from_u128(7);
    let project = Uuid::from_u128(9);
    assert_eq!(
        pause_scope(&target("factory", None, None)),
        ("platform", Uuid::nil())
    );
    assert_eq!(
        pause_scope(&target("platform_collector", None, None)),
        ("platform", Uuid::nil())
    );
    assert_eq!(
        pause_scope(&target("operator_collector", Some(tenant), None)),
        ("tenant", tenant)
    );
    assert_eq!(
        pause_scope(&target("merchant_recipient", Some(tenant), Some(project))),
        ("project", project)
    );
    assert_eq!(
        pause_scope(&target("deposit", Some(tenant), Some(project))),
        ("project", project)
    );
}

#[derive(Clone, Copy, PartialEq)]
enum LogsMode {
    /// Refuse windows wider than this many blocks with HTTP 413
    /// and serve narrower windows as empty logs.
    TooLargeAbove(u64),
    /// Refuse every window with HTTP 413, however narrow.
    AlwaysTooLarge,
    /// Fail every window with a non-too-large HTTP 500.
    Http500,
}

/// Reads one hex block argument (`"fromBlock":"0x..."`) out of a raw
/// JSON-RPC request body captured by the mock server.
fn mock_block_arg(req: &str, key: &str) -> u64 {
    let needle = format!("\"{key}\":\"0x");
    let start = req.find(&needle).expect("block arg present") + needle.len();
    let end = req[start..].find('"').expect("block arg terminated") + start;
    u64::from_str_radix(&req[start..end], 16).expect("hex block arg")
}

/// Spawns a stub HTTP JSON-RPC server in the watcher tests' pattern.
/// Every `eth_getLogs` window width (`toBlock - fromBlock + 1`) is
/// recorded into `spans` before the mode decides the answer.
async fn spawn_mock_rpc(mode: LogsMode, spans: Arc<Mutex<Vec<u64>>>) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind mock rpc");
    let addr = listener.local_addr().expect("mock rpc addr");
    tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let spans = Arc::clone(&spans);
            tokio::spawn(async move {
                let mut buf = vec![0u8; 16384];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let mut status_line = "200 OK";
                let body = if req.contains("eth_getLogs") {
                    let from = mock_block_arg(&req, "fromBlock");
                    let to = mock_block_arg(&req, "toBlock");
                    let width = to.saturating_sub(from).saturating_add(1);
                    spans.lock().expect("spans lock").push(width);
                    match mode {
                        LogsMode::TooLargeAbove(threshold) if width > threshold => {
                            status_line = "413 Payload Too Large";
                            String::new()
                        }
                        LogsMode::AlwaysTooLarge => {
                            status_line = "413 Payload Too Large";
                            String::new()
                        }
                        LogsMode::Http500 => {
                            status_line = "500 Internal Server Error";
                            String::new()
                        }
                        LogsMode::TooLargeAbove(_) => {
                            json!({ "jsonrpc": "2.0", "id": 1, "result": [] }).to_string()
                        }
                    }
                } else {
                    json!({ "jsonrpc": "2.0", "id": 1, "error": { "code": -32601, "message": "unknown method" } })
                        .to_string()
                };
                let resp = format!(
                    "HTTP/1.1 {status_line}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = sock.write_all(resp.as_bytes()).await;
            });
        }
    });
    format!("http://{addr}")
}

async fn run_scan(
    url: String,
    from: u64,
    latest: u64,
    max_block_span: u64,
) -> Result<std::collections::HashMap<String, super::BlacklistEvent>, String> {
    let http = reqwest::Client::new();
    let urls = vec![url];
    let addresses = vec!["0x2222222222222222222222222222222222222222".to_string()];
    scan_events(
        &http,
        &urls,
        84532,
        "0x1111111111111111111111111111111111111111",
        TokenKind::CircleUsdc,
        &addresses,
        from,
        latest,
        max_block_span,
    )
    .await
}

#[tokio::test]
async fn scan_events_splits_past_413_and_succeeds_in_one_call() {
    let spans = Arc::new(Mutex::new(Vec::new()));
    let url = spawn_mock_rpc(LogsMode::TooLargeAbove(100), Arc::clone(&spans)).await;
    // One window of 520 blocks at the configured span: the mock
    // refuses anything over 100 blocks, so the scan must halve
    // (520 -> 500 -> 250 -> 125 -> 62) until windows fit, and the
    // reduced span must carry through the rest of the scan.
    let found = run_scan(url, 0, 519, 1000)
        .await
        .expect("scan must split past the 413 refusals, not fail");
    assert!(found.is_empty());
    let recorded = spans.lock().expect("spans lock").clone();
    assert_eq!(recorded.first(), Some(&520));
    assert!(
        recorded.iter().any(|width| *width <= 100),
        "spans must shrink until they fit: {recorded:?}"
    );
    assert!(
        recorded.iter().all(|width| *width <= 520),
        "spans must never grow back: {recorded:?}"
    );
    let first_fitting = recorded
        .iter()
        .position(|width| *width <= 100)
        .expect("a fitting span was recorded");
    assert!(
        recorded[first_fitting..].iter().all(|width| *width <= 100),
        "the reduced span must persist for the remaining windows: {recorded:?}"
    );
}

#[tokio::test]
async fn scan_events_returns_err_on_non_too_large_error() {
    let spans = Arc::new(Mutex::new(Vec::new()));
    let url = spawn_mock_rpc(LogsMode::Http500, Arc::clone(&spans)).await;
    let err = run_scan(url, 0, 519, 1000)
        .await
        .expect_err("a non-too-large error must fail the scan");
    assert!(err.contains("500"), "unexpected error: {err}");
}

#[tokio::test]
async fn scan_events_gives_up_at_span_one_on_always_413() {
    let spans = Arc::new(Mutex::new(Vec::new()));
    let url = spawn_mock_rpc(LogsMode::AlwaysTooLarge, Arc::clone(&spans)).await;
    let err = run_scan(url, 0, 7, 8)
        .await
        .expect_err("an always-413 endpoint must fail the scan at span 1");
    assert!(err.contains("413"), "unexpected error: {err}");
    assert_eq!(
        spans.lock().expect("spans lock").clone(),
        vec![8, 4, 2, 1],
        "the scan must halve down to span 1 and then give up, not loop"
    );
}
