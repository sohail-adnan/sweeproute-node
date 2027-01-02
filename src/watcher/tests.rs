//! Watcher tests, including the C9.E1 DB-backed reorg proof against a real
//! PostgreSQL database (`SWEEPROUTE_TEST_DATABASE_URL`, CI Postgres service;
//! fails closed when unset — a silently skipped reorg proof is not proof).

use std::sync::{Arc, Mutex};

use sqlx::Row;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use uuid::Uuid;

use super::*;
use crate::db::NodeDb;

#[test]
fn parses_erc20_transfer_and_reorg_flag() {
    let log = json!({
        "address": "0x833589fCD6eDb6E08f4c7C32D4f71b54bdA02913",
        "topics": [
            ERC20_TRANSFER_TOPIC,
            "0x0000000000000000000000001111111111111111111111111111111111111111",
            "0x0000000000000000000000002222222222222222222222222222222222222222"
        ],
        "data": "0x0000000000000000000000000000000000000000000000000000000002faf080",
        "transactionHash": "0xaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        "logIndex": "0x3",
        "blockNumber": "0x100",
        "removed": true
    });
    let parsed = parse_transfer_log(&log).unwrap();
    assert_eq!(parsed.amount, 50_000_000);
    assert!(parsed.removed);
    assert_eq!(parsed.block_number, 256);
    // Sender and recipient come from topics 1 and 2 (the
    // payout-receipt hook records both, C42).
    assert_eq!(
        parsed.from_address,
        "0x1111111111111111111111111111111111111111"
    );
    assert_eq!(
        parsed.to_address,
        "0x2222222222222222222222222222222222222222"
    );
}

#[test]
fn computes_status_transitions() {
    assert_eq!(
        crate::db::ledger::next_payment_status(0, 100, 10, 6),
        "pending"
    );
    assert_eq!(
        crate::db::ledger::next_payment_status(50, 100, 10, 6),
        "scanning"
    );
    assert_eq!(
        crate::db::ledger::next_payment_status(100, 100, 5, 6),
        "confirming"
    );
    assert_eq!(
        crate::db::ledger::next_payment_status(100, 100, 6, 6),
        "complete"
    );
}

#[test]
fn test_reorg_absence_reconciles() {
    let recorded = vec![
        ("0xaaa".to_string(), 0i32, 100u64),
        ("0xbbb".to_string(), 1i32, 102u64),
    ];
    let seen = vec![("0xaaa".to_string(), 0i32)];
    let dropped = find_absent_events_in_window(&recorded, &seen, 95, 105);
    assert_eq!(dropped, vec![("0xbbb".to_string(), 1i32)]);
}

#[test]
fn test_watcher_no_starvation() {
    let addrs = vec!["a", "b", "c", "d", "e"];
    let c1 = rotate_watched_fair(&addrs, 0, 2);
    let c2 = rotate_watched_fair(&addrs, 2, 2);
    let c3 = rotate_watched_fair(&addrs, 4, 2);
    assert_eq!(c1, vec!["a", "b"]);
    assert_eq!(c2, vec!["c", "d"]);
    assert_eq!(c3, vec!["e", "a"]);
}

#[tokio::test]
async fn test_p0_4_watcher_catchup_pagination_and_isolation() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    // 1. First run MUST honor initial_lookback / start_block_override (never skip right to head).
    let w_init = compute_sync_window(0, 5000, 20, 2000, 200, None).unwrap();
    assert_eq!(w_init, (3000, 3200));
    let w_override = compute_sync_window(0, 5000, 20, 2000, 200, Some(4200)).unwrap();
    assert_eq!(w_override, (4200, 4400));

    // Span smaller than overlap must still advance past last_block.
    let (f_stall, t_stall) = compute_sync_window(1000, 5000, 64, 2000, 10, None).unwrap();
    assert_eq!(f_stall, 991);
    assert!(
        t_stall > 1000,
        "cursor must advance, got to_block={t_stall}"
    );
    assert_eq!(t_stall - f_stall, 10, "configured span is a hard bound");

    // 2. Outage >200 blocks produces contiguous catch-up spans with zero skipped blocks.
    let (f0, t0) = compute_sync_window(1000, 1500, 20, 2000, 200, None).unwrap();
    assert_eq!((f0, t0), (980, 1180));
    assert_eq!(t0 + 1, 1181);

    // 3. >5000 addresses rotate cleanly with zero truncation.
    let all_5200: Vec<usize> = (0..5200).collect();
    let (rotated, cursor) = rotate_watched_addresses(&all_5200, 0, 100);
    assert_eq!(rotated.len(), 5200);
    assert_eq!(rotated, all_5200);
    assert_eq!(cursor, 100);
    let (rotated, next_cursor) = rotate_watched_addresses(&all_5200, cursor, 100);
    assert_eq!(rotated[0], 100);
    assert_eq!(rotated[100], 200);
    assert_eq!(rotated[5199], 99);
    assert_eq!(next_cursor, 200);

    // 4. Live mock RPC: chunk failures are isolated; malformed responses are not treated as empty logs.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let healthy_addr = "0x2222222222222222222222222222222222222222";
    tokio::spawn(async move {
        for step in 0..4 {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 8192];
            let _ = sock.read(&mut buf).await.unwrap();
            let body = if step == 0 {
                json!({ "jsonrpc": "2.0", "id": 1, "error": { "code": -32000, "message": "poison chunk" } }).to_string()
            } else if step == 1 {
                json!({
                    "jsonrpc": "2.0",
                    "id": 1,
                    "result": [{
                        "address": "0x833589fCD6eDb6E08f4c7C32D4f71b54bdA02913",
                        "topics": [
                            ERC20_TRANSFER_TOPIC,
                            "0x0000000000000000000000001111111111111111111111111111111111111111",
                            "0x0000000000000000000000002222222222222222222222222222222222222222"
                        ],
                        "data": "0x0000000000000000000000000000000000000000000000000000000002faf080",
                        "transactionHash": "0xbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
                        "logIndex": "0x0",
                        "blockNumber": "0x101",
                        "removed": false
                    }]
                }).to_string()
            } else if step == 2 {
                json!({ "jsonrpc": "2.0", "id": 1, "result": null }).to_string()
            } else {
                json!({
                    "jsonrpc": "2.0",
                    "id": 1,
                    "result": [{ "topics": [ERC20_TRANSFER_TOPIC] }]
                })
                .to_string()
            };
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = sock.write_all(resp.as_bytes()).await;
        }
    });

    let http = reqwest::Client::new();
    let addrs = vec![
        "0x1111111111111111111111111111111111111111".to_string(),
        healthy_addr.to_string(),
    ];
    let (ok_chunks, errs) =
        fetch_logs_chunks_isolated(&http, &format!("http://{addr}"), 250, 300, &addrs, 1).await;
    assert_eq!(
        errs.len(),
        1,
        "poison chunk error must be captured so cursor cannot advance"
    );
    assert!(errs[0].message.contains("poison chunk"));
    assert_eq!(
        ok_chunks.len(),
        1,
        "healthy chunk must still be processed despite poison chunk"
    );
    assert_eq!(ok_chunks[0].1.len(), 1);
    assert_eq!(ok_chunks[0].1[0].amount, 50_000_000);
    assert_eq!(ok_chunks[0].1[0].to_address.to_lowercase(), healthy_addr);

    for expected_error in ["not an array", "malformed transfer log"] {
        let (ok_chunks, errs) =
            fetch_logs_chunks_isolated(&http, &format!("http://{addr}"), 250, 300, &addrs[..1], 1)
                .await;
        assert_eq!(ok_chunks.len(), 0);
        assert_eq!(errs.len(), 1);
        assert!(errs[0].message.contains(expected_error));
    }
}

const CHAIN_ID: i64 = 84532;
const DEPOSIT: &str = "0x2222222222222222222222222222222222222222";
const TOKEN: &str = "0x036cbd53842c5426634e7929541ec2318f3dcf7e";
const TX_HASH: &str = "0xaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const AMOUNT: &str = "1050000";

#[derive(Clone, Copy, PartialEq)]
enum LogsMode {
    /// Canonical rescan returns no logs: the recorded deposit vanished.
    Absent,
    /// eth_getLogs chunk fails at the RPC layer.
    RpcError,
    /// Canonical log replays the recorded key with a different amount,
    /// which must fail at the database layer.
    ConflictingAmount,
    /// The endpoint refuses windows wider than 100 blocks with
    /// HTTP 413 and serves narrow windows as empty logs.
    TooLargeWide,
}

/// Reads one hex block argument (`"fromBlock":"0x..."`) out of a raw
/// JSON-RPC request body captured by the mock server.
fn mock_block_arg(req: &str, key: &str) -> u64 {
    let needle = format!("\"{key}\":\"0x");
    let start = req.find(&needle).expect("block arg present") + needle.len();
    let end = req[start..].find('"').expect("block arg terminated") + start;
    u64::from_str_radix(&req[start..end], 16).expect("hex block arg")
}

struct MockRpc {
    latest_block: Mutex<u64>,
    logs_mode: Mutex<LogsMode>,
}

async fn spawn_mock_rpc(state: Arc<MockRpc>) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind mock rpc");
    let addr = listener.local_addr().expect("mock rpc addr");
    tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let state = Arc::clone(&state);
            tokio::spawn(async move {
                let mut buf = vec![0u8; 16384];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let mut status_line = "200 OK";
                let body = if req.contains("eth_getLogs")
                    && *state.logs_mode.lock().expect("mode lock") == LogsMode::TooLargeWide
                {
                    let from = mock_block_arg(&req, "fromBlock");
                    let to = mock_block_arg(&req, "toBlock");
                    if to.saturating_sub(from) > 100 {
                        status_line = "413 Payload Too Large";
                        String::new()
                    } else {
                        json!({ "jsonrpc": "2.0", "id": 1, "result": [] }).to_string()
                    }
                } else if req.contains("eth_chainId") {
                    json!({ "jsonrpc": "2.0", "id": 1, "result": "0x14a34" }).to_string()
                } else if req.contains("eth_blockNumber") {
                    let latest = *state.latest_block.lock().expect("latest lock");
                    json!({ "jsonrpc": "2.0", "id": 1, "result": format!("0x{latest:x}") })
                        .to_string()
                } else if req.contains("eth_getLogs") {
                    match *state.logs_mode.lock().expect("mode lock") {
                        LogsMode::TooLargeWide => {
                            // Handled before this chain: narrow windows
                            // answer with empty logs above.
                            json!({ "jsonrpc": "2.0", "id": 1, "result": [] }).to_string()
                        }
                        LogsMode::Absent => {
                            json!({ "jsonrpc": "2.0", "id": 1, "result": [] }).to_string()
                        }
                        LogsMode::RpcError => json!({
                            "jsonrpc": "2.0", "id": 1,
                            "error": { "code": -32000, "message": "chunk boom" }
                        })
                        .to_string(),
                        LogsMode::ConflictingAmount => json!({
                            "jsonrpc": "2.0", "id": 1,
                            "result": [{
                                "address": TOKEN,
                                "topics": [
                                    ERC20_TRANSFER_TOPIC,
                                    "0x0000000000000000000000001111111111111111111111111111111111111111",
                                    "0x0000000000000000000000002222222222222222222222222222222222222222"
                                ],
                                // 999999 != recorded 1050000 for the same (tx, log_index)
                                "data": "0x00000000000000000000000000000000000000000000000000000000000f423f",
                                "transactionHash": TX_HASH,
                                "logIndex": "0x0",
                                "blockNumber": "0x401",
                                "removed": false
                            }]
                        })
                        .to_string(),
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

async fn seed_complete_payment(db: &NodeDb) -> Uuid {
    let pool = db.test_pool();
    sqlx::query(
        "TRUNCATE webhook_deliveries, deposit_events, payments, deposit_addresses,
                  projects, tenants, chain_sync_state, audit_logs CASCADE",
    )
    .execute(pool)
    .await
    .expect("truncate scratch db");
    let tenant = Uuid::new_v4();
    let project = Uuid::new_v4();
    let deposit_id = Uuid::new_v4();
    let payment = Uuid::new_v4();
    sqlx::query("INSERT INTO tenants (id, name, mode, operator_collector) VALUES ($1,'c9','hybrid','0x3333333333333333333333333333333333333333')")
        .bind(tenant).execute(pool).await.expect("tenant");
    sqlx::query(
        "INSERT INTO projects (id, tenant_id, name, recipient_address, api_key_hash)
         VALUES ($1,$2,'c9','0x4444444444444444444444444444444444444444','test-hash')",
    )
    .bind(project)
    .bind(tenant)
    .execute(pool)
    .await
    .expect("project");
    sqlx::query(
        "INSERT INTO deposit_addresses (id, project_id, chain_id, order_id, order_id_bytes32, salt,
                                        recipient_address, operator_collector, deposit_address, token_address)
         VALUES ($1,$2,$3,'c9-order','0x00','0x00','0x4444444444444444444444444444444444444444',
                 '0x3333333333333333333333333333333333333333',$4,$5)",
    )
    .bind(deposit_id).bind(project).bind(CHAIN_ID).bind(DEPOSIT).bind(TOKEN)
    .execute(pool).await.expect("deposit address");
    sqlx::query(
        "INSERT INTO payments (id, project_id, deposit_address_id, chain_id, token_address, token_symbol,
                               token_decimals, base_amount, expected_amount, received_amount, fee_payer_mode,
                               status, tx_hash, log_index, confirmations, expires_at)
         VALUES ($1,$2,$3,$4,$5,'USDC',6,$6,$6,$6,'merchant_absorbs','complete',$7,0,21, now() + interval '1 hour')",
    )
    .bind(payment).bind(project).bind(deposit_id).bind(CHAIN_ID).bind(TOKEN).bind(AMOUNT).bind(TX_HASH)
    .execute(pool).await.expect("payment");
    sqlx::query(
        "INSERT INTO deposit_events (id, payment_id, chain_id, tx_hash, log_index, block_number, amount, removed)
         VALUES ($1,$2,$3,$4,0,1000,$5,false)",
    )
    .bind(Uuid::new_v4()).bind(payment).bind(CHAIN_ID).bind(TX_HASH).bind(AMOUNT)
    .execute(pool).await.expect("deposit event");
    db.set_last_processed_block(CHAIN_ID, 1010)
        .await
        .expect("cursor seed");
    payment
}

async fn payment_state(db: &NodeDb, payment: Uuid) -> (String, String) {
    let row = sqlx::query("SELECT status, received_amount FROM payments WHERE id = $1")
        .bind(payment)
        .fetch_one(db.test_pool())
        .await
        .expect("payment row");
    (row.get("status"), row.get("received_amount"))
}

#[tokio::test]
async fn c9_db_backed_reorg_downgrades_complete_payment_and_never_advances_cursor_on_error() {
    let url = std::env::var("SWEEPROUTE_TEST_DATABASE_URL").expect(
        "SWEEPROUTE_TEST_DATABASE_URL must point at a scratch Postgres (CI service); \
         C9 reorg proof must not silently skip",
    );
    // The seed truncates tables: refuse anything but a test-named database.
    let db_name = url
        .split('?')
        .next()
        .and_then(|u| u.rsplit('/').next())
        .unwrap_or_default();
    assert!(
        db_name.contains("test"),
        "SWEEPROUTE_TEST_DATABASE_URL database name must contain 'test' (got '{db_name}'); \
         refusing to truncate a non-test database"
    );
    let db = NodeDb::connect_isolated_test_db(&url, "c9").await;
    db.migrate().await.expect("migrate scratch db");
    let payment = seed_complete_payment(&db).await;

    let state = Arc::new(MockRpc {
        latest_block: Mutex::new(1020),
        logs_mode: Mutex::new(LogsMode::Absent),
    });
    let rpc_url = spawn_mock_rpc(Arc::clone(&state)).await;
    let cfg = ChainRpcConfig {
        chain_id: CHAIN_ID as u64,
        rpc_urls: vec![rpc_url],
        confirmations: 2,
        max_block_span: 1000,
    };
    let http = reqwest::Client::new();
    let mut cursor = 0usize;

    // 1. Rescan absence: a complete unswept payment whose deposit vanished
    //    from canonical eth_getLogs is downgraded, never left complete.
    sync_chain_once(
        &db,
        &http,
        &cfg,
        &mut cursor,
        #[cfg(feature = "fiat-whop")]
        None,
    )
    .await
    .expect("absence rescan succeeds");
    assert_eq!(
        payment_state(&db, payment).await,
        ("pending".to_string(), "0".to_string()),
        "complete payment must downgrade when its deposit is reorged away"
    );
    let removed: bool = sqlx::query("SELECT removed FROM deposit_events WHERE payment_id = $1")
        .bind(payment)
        .fetch_one(db.test_pool())
        .await
        .expect("event row")
        .get("removed");
    assert!(removed, "deposit event must be marked removed");
    let hooks = sqlx::query(
        "SELECT event_type, payload FROM webhook_deliveries WHERE payload->>'paymentId' = $1",
    )
    .bind(payment.to_string())
    .fetch_all(db.test_pool())
    .await
    .expect("webhook rows");
    assert_eq!(hooks.len(), 1, "exactly one downgrade webhook enqueued");
    assert_eq!(hooks[0].get::<String, _>("event_type"), "payment.pending");
    let payload: serde_json::Value = hooks[0].get("payload");
    assert_eq!(payload["reorged"], json!(true));
    assert_eq!(payload["previousStatus"], json!("complete"));
    assert_eq!(
        db.get_last_processed_block(CHAIN_ID).await.expect("cursor"),
        1020,
        "successful rescan advances the cursor"
    );

    // Restore the complete payment for the error phases.
    sqlx::query("UPDATE payments SET status='complete', received_amount=$2 WHERE id=$1")
        .bind(payment)
        .bind(AMOUNT)
        .execute(db.test_pool())
        .await
        .expect("restore payment");
    sqlx::query("UPDATE deposit_events SET removed=false WHERE payment_id=$1")
        .bind(payment)
        .execute(db.test_pool())
        .await
        .expect("restore event");

    // 2. Chunk/RPC error: sync fails, cursor does not advance, and the
    //    complete payment is not downgraded on missing data.
    *state.latest_block.lock().expect("latest lock") = 1030;
    *state.logs_mode.lock().expect("mode lock") = LogsMode::RpcError;
    let err = sync_chain_once(
        &db,
        &http,
        &cfg,
        &mut cursor,
        #[cfg(feature = "fiat-whop")]
        None,
    )
    .await
    .expect_err("chunk error must fail the sync");
    assert!(err.contains("chunk boom"), "unexpected error: {err}");
    assert_eq!(
        db.get_last_processed_block(CHAIN_ID).await.expect("cursor"),
        1020,
        "cursor must not advance on chunk error"
    );
    assert_eq!(
        payment_state(&db, payment).await.0,
        "complete",
        "chunk error must not downgrade a complete payment"
    );

    // 3. DB-layer error (recorded event key replayed with a different
    //    amount): sync fails and the cursor still does not advance.
    *state.logs_mode.lock().expect("mode lock") = LogsMode::ConflictingAmount;
    let err = sync_chain_once(
        &db,
        &http,
        &cfg,
        &mut cursor,
        #[cfg(feature = "fiat-whop")]
        None,
    )
    .await
    .expect_err("conflicting deposit event must fail the sync");
    assert!(
        err.contains("apply_deposit_event"),
        "unexpected error: {err}"
    );
    assert_eq!(
        db.get_last_processed_block(CHAIN_ID).await.expect("cursor"),
        1020,
        "cursor must not advance on DB error"
    );
    assert_eq!(
        payment_state(&db, payment).await,
        ("complete".to_string(), AMOUNT.to_string()),
        "DB error must leave the complete payment untouched"
    );
}

#[tokio::test]
async fn adaptive_window_splits_past_413_and_cursor_advances() {
    let url = std::env::var("SWEEPROUTE_TEST_DATABASE_URL").expect(
        "SWEEPROUTE_TEST_DATABASE_URL must point at a scratch Postgres (CI service); \
         the adaptive-window proof must not silently skip",
    );
    let db_name = url
        .split('?')
        .next()
        .and_then(|u| u.rsplit('/').next())
        .unwrap_or_default();
    assert!(
        db_name.contains("test"),
        "SWEEPROUTE_TEST_DATABASE_URL database name must contain 'test' (got '{db_name}')"
    );
    let db = NodeDb::connect_isolated_test_db(&url, "adaptive413").await;
    db.migrate().await.expect("migrate scratch db");
    seed_complete_payment(&db).await;
    // Rewind the cursor so the next window is 540 blocks wide: the
    // mock refuses anything over 100 blocks with HTTP 413.
    db.set_last_processed_block(CHAIN_ID, 500)
        .await
        .expect("cursor rewind");

    let state = Arc::new(MockRpc {
        latest_block: Mutex::new(1020),
        logs_mode: Mutex::new(LogsMode::TooLargeWide),
    });
    let rpc_url = spawn_mock_rpc(Arc::clone(&state)).await;
    let cfg = ChainRpcConfig {
        chain_id: CHAIN_ID as u64,
        rpc_urls: vec![rpc_url],
        confirmations: 2,
        max_block_span: 1000,
    };
    let http = reqwest::Client::new();
    let mut cursor = 0usize;

    sync_chain_once(
        &db,
        &http,
        &cfg,
        &mut cursor,
        #[cfg(feature = "fiat-whop")]
        None,
    )
    .await
    .expect("sync must split past the 413 refusals, not fail");
    assert_eq!(
        db.get_last_processed_block(CHAIN_ID).await.expect("cursor"),
        1020,
        "cursor must advance to the chain head after splitting"
    );

    // The trap must not reform at the next wide window either.
    *state.latest_block.lock().expect("latest lock") = 1030;
    sync_chain_once(
        &db,
        &http,
        &cfg,
        &mut cursor,
        #[cfg(feature = "fiat-whop")]
        None,
    )
    .await
    .expect("second sync must also succeed");
    assert_eq!(
        db.get_last_processed_block(CHAIN_ID).await.expect("cursor"),
        1030,
        "cursor must keep advancing after the first catch-up"
    );
}

#[test]
fn halve_window_splits_until_single_block() {
    assert_eq!(halve_window(0, 1000), Some(((0, 500), (501, 1000))));
    assert_eq!(halve_window(5, 6), Some(((5, 5), (6, 6))));
    assert_eq!(halve_window(5, 5), None);
    assert_eq!(halve_window(6, 5), None);
}

#[tokio::test]
async fn http_413_chunk_error_is_flagged_too_large() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let (mut sock, _) = listener.accept().await.unwrap();
        let mut buf = [0u8; 8192];
        let _ = sock.read(&mut buf).await.unwrap();
        let resp =
            "HTTP/1.1 413 Payload Too Large\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
        let _ = sock.write_all(resp.as_bytes()).await;
    });
    let http = reqwest::Client::new();
    let addrs = vec!["0x1111111111111111111111111111111111111111".to_string()];
    let (ok_chunks, errs) =
        fetch_logs_chunks_isolated(&http, &format!("http://{addr}"), 250, 300, &addrs, 1).await;
    assert_eq!(ok_chunks.len(), 0);
    assert_eq!(errs.len(), 1);
    assert!(errs[0].too_large, "413 chunk must be flagged too-large");
    assert!(!errs[0].availability, "413 chunk is not an outage");
    assert!(errs[0].message.contains("413"), "{}", errs[0].message);
}

#[test]
fn c11_large_backlog_resume_is_chunk_bounded() {
    // 10,000 watched addresses: the first fetched/applied unit is one
    // 100-address chunk, and rotation loses none of them.
    let all: Vec<usize> = (0..10_000).collect();
    let (rotated, cursor) = rotate_watched_addresses(&all, 0, LOG_ADDR_CHUNK_SIZE);
    assert_eq!(rotated.len(), 10_000);
    let chunks: Vec<&[usize]> = rotated.chunks(LOG_ADDR_CHUNK_SIZE).collect();
    assert_eq!(chunks.len(), 100);
    assert_eq!(chunks[0].len(), 100);
    assert_eq!(cursor, 100);
    // A stale cursor resumes in bounded spans: the first span covers at
    // most max_block_span blocks past the overlap, never the whole gap.
    let (from, to) = compute_sync_window(1_000, 500_000, 20, 2000, 1000, None).unwrap();
    assert_eq!(from, 980);
    assert!(to - from <= 1000, "first resume span must be bounded");
    assert_eq!(MAX_CATCHUP_SPANS, 20);
}
