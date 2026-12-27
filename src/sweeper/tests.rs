use super::*;
use serde_json::{json, Value};
use sweeproute_core::constants::MAX_BATCH_SIZE;
use sweeproute_core::evm::{keccak256, normalize_order_id};

#[test]
fn golden_calldata_matches_solidity_byte_for_byte() {
    let item = SweepItem {
        terms: DepositTerms {
            recipient: parse_address("0x000000000000000000000000000000000000A001").unwrap(),
            operator_collector: parse_address("0x00000000000000000000000000000000000009E2")
                .unwrap(),
            order_id: normalize_order_id("golden-order-1").unwrap(),
            token: parse_address("0xa0Cb889707d426A7A386870A03bc70d1b0697598").unwrap(),
            expected_decimals: 6,
            flat_fee_usd_micros: 1_000_000,
            platform_fee_bps: 100,
            operator_fee_bps: 200,
            min_gross_amount: 50_000_000,
        },
        min_net_amount: 48_500_000,
    };
    let calldata = encode_sweep_many_calldata(&[item]);
    assert_eq!(
        calldata,
        "0xde7b466200000000000000000000000000000000000000000000000000000000000000200000000000000000000000000000000000000000000000000000000000000001000000000000000000000000000000000000000000000000000000000000a00100000000000000000000000000000000000000000000000000000000000009e2f6abcee61f40318133e4923c1b9779e013fcc05f3b827ed187b2989b744ec146000000000000000000000000a0cb889707d426a7a386870a03bc70d1b0697598000000000000000000000000000000000000000000000000000000000000000600000000000000000000000000000000000000000000000000000000000f4240000000000000000000000000000000000000000000000000000000000000006400000000000000000000000000000000000000000000000000000000000000c80000000000000000000000000000000000000000000000000000000002faf0800000000000000000000000000000000000000000000000000000000002e40d20"
    );
}

#[test]
fn enforces_max_batch_size() {
    let item = SweepItem {
        terms: DepositTerms {
            recipient: [1u8; 20],
            operator_collector: ZERO_ADDRESS,
            order_id: [2u8; 32],
            token: [3u8; 20],
            expected_decimals: 6,
            flat_fee_usd_micros: 1_000_000,
            platform_fee_bps: 100,
            operator_fee_bps: 0,
            min_gross_amount: 50_000_000,
        },
        min_net_amount: 48_500_000,
    };
    let too_many = vec![item; MAX_BATCH_SIZE + 1];
    assert!(validate_sweep_batch(&too_many).is_err());
}

#[test]
fn test_min_net_amount_positive() {
    let good = SweepCandidate {
        payment_id: Uuid::new_v4(),
        deposit_address_id: Uuid::new_v4(),
        chain_id: 8453,
        token_address: sweeproute_core::constants::BASE_MAINNET_USDC.to_string(),
        expected_decimals: 6,
        flat_fee_usd_micros: 1_000_000,
        platform_fee_bps: 100,
        operator_fee_bps: 200,
        min_gross_amount: "50000000".to_string(),
        recipient_address: "0x000000000000000000000000000000000000A001".to_string(),
        operator_collector: "0x00000000000000000000000000000000000009E2".to_string(),
        order_id_bytes32: format!("0x{}", "11".repeat(32)),
        received_amount: "50000000".to_string(),
    };
    let (calldata, total) = build_calldata_from_candidates(std::slice::from_ref(&good)).unwrap();
    assert_eq!(total, 50_000_000);
    // Last 32-byte word is min_net_amount = 47_500_000 (0x02d4c860) — strictly > 0!
    assert!(!calldata.ends_with(&"0".repeat(64)));

    let mut dust = good;
    dust.received_amount = "500000".to_string();
    assert!(build_calldata_from_candidates(&[dust]).is_err());
}

#[test]
fn test_confirm_without_tx_rejected() {
    let tx = format!("0x{}", "ab".repeat(32));
    assert!(validate_chain_confirmation(None, Some("0x1")).is_err());
    assert!(validate_chain_confirmation(Some(""), Some("0x1")).is_err());
    assert!(validate_chain_confirmation(Some(&tx), None).is_err());
    assert!(validate_chain_confirmation(Some(&tx), Some("0x0")).is_err());
    assert_eq!(
        validate_chain_confirmation(Some(&tx), Some("0x1")).unwrap(),
        tx
    );
}

#[tokio::test]
async fn test_sweep_submitted_by_relayer() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let tx = format!("0x{}", "cd".repeat(32));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let tx_clone = tx.clone();
    tokio::spawn(async move {
        let (mut sock, _) = listener.accept().await.unwrap();
        let mut buf = [0u8; 4096];
        let _ = sock.read(&mut buf).await;
        let body = format!(r#"{{"txHash":"{tx_clone}"}}"#);
        let resp = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body);
        let _ = sock.write_all(resp.as_bytes()).await;
    });
    let http = reqwest::Client::new();
    let got = submit_batch_via_relayer_idempotent(
        &http,
        &format!("http://{addr}/submit"),
        None,
        "legacy-call",
        84532,
        "0x1000000000000000000000000000000000000001",
        "0xde7b4662",
    )
    .await
    .unwrap();
    assert_eq!(got, tx);
}

#[tokio::test]
async fn test_p0_1_confirm_verifies_exact_submitted_tx() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let factory = "0x1000000000000000000000000000000000000001";
    let wrong_factory = "0x2000000000000000000000000000000000000002";
    // Well-formed 1-item sweepMany calldata: selector + offset + len=1 + 320-byte item.
    let calldata_owned = format!("0xde7b4662{:064x}{:064x}{}", 32u64, 1u64, "00".repeat(320));
    let calldata = calldata_owned.as_str();
    let tx = format!("0x{}", "aa".repeat(32));
    // Topic must be keccak256 of the exact factory event signature.
    assert_eq!(
        BATCH_SWEEP_COMPLETED_TOPIC,
        format!(
            "0x{}",
            hex::encode(keccak256(
                b"BatchSweepCompleted(uint256,uint256,uint256,uint256,uint256)"
            ))
        )
    );
    let counts = |total: u64, swept: u64, empty: u64, skipped: u64, failed: u64| {
        format!("0x{total:064x}{swept:064x}{empty:064x}{skipped:064x}{failed:064x}")
    };
    let good_tx =
        serde_json::json!({ "hash": tx, "to": factory, "input": calldata, "value": "0x0" });
    let good_rc = serde_json::json!({
        "status": "0x1",
        "to": factory,
        "transactionHash": tx,
        "blockNumber": "0x64",
        "logs": [{ "address": factory, "topics": [BATCH_SWEEP_COMPLETED_TOPIC], "data": counts(1, 1, 0, 0, 0) }]
    });
    // Factory emits BatchSweepCompleted even when items fail/skip:
    // a status-0x1 tx with swept=0 must NOT confirm the batch.
    let failed_items_rc = serde_json::json!({
        "status": "0x1", "to": factory, "transactionHash": tx, "blockNumber": "0x64",
        "logs": [{ "address": factory, "topics": [BATCH_SWEEP_COMPLETED_TOPIC], "data": counts(1, 0, 0, 0, 1) }]
    });
    assert!(validate_sweep_tx_match(
        &tx,
        84532,
        84532,
        factory,
        calldata,
        105,
        2,
        &good_tx,
        &failed_items_rc
    )
    .is_err());
    let skipped_items_rc = serde_json::json!({
        "status": "0x1", "to": factory, "transactionHash": tx, "blockNumber": "0x64",
        "logs": [{ "address": factory, "topics": [BATCH_SWEEP_COMPLETED_TOPIC], "data": counts(1, 0, 1, 0, 0) }]
    });
    assert!(validate_sweep_tx_match(
        &tx,
        84532,
        84532,
        factory,
        calldata,
        105,
        2,
        &good_tx,
        &skipped_items_rc
    )
    .is_err());
    // RPC returning a different tx/receipt must not confirm this batch.
    let other_tx = serde_json::json!({ "hash": format!("0x{}", "bb".repeat(32)), "to": factory, "input": calldata });
    assert!(validate_sweep_tx_match(
        &tx, 84532, 84532, factory, calldata, 105, 2, &other_tx, &good_rc
    )
    .is_err());
    let other_rc = serde_json::json!({
        "status": "0x1", "to": factory, "transactionHash": format!("0x{}", "bb".repeat(32)), "blockNumber": "0x64",
        "logs": [{ "address": factory, "topics": [BATCH_SWEEP_COMPLETED_TOPIC], "data": counts(1, 1, 0, 0, 0) }]
    });
    assert!(validate_sweep_tx_match(
        &tx, 84532, 84532, factory, calldata, 105, 2, &good_tx, &other_rc
    )
    .is_err());

    // Negative cases on exact production validator
    assert!(
        validate_sweep_tx_match(&tx, 84532, 1, factory, calldata, 105, 2, &good_tx, &good_rc)
            .is_err()
    );
    let bad_to_tx = serde_json::json!({ "hash": tx, "to": wrong_factory, "input": calldata });
    assert!(validate_sweep_tx_match(
        &tx, 84532, 84532, factory, calldata, 105, 2, &bad_to_tx, &good_rc
    )
    .is_err());
    let bad_data_tx = serde_json::json!({ "hash": tx, "to": factory, "input": "0xdeadbeef" });
    assert!(validate_sweep_tx_match(
        &tx,
        84532,
        84532,
        factory,
        calldata,
        105,
        2,
        &bad_data_tx,
        &good_rc
    )
    .is_err());
    let no_log_rc = serde_json::json!({ "status": "0x1", "to": factory, "transactionHash": tx, "blockNumber": "0x64", "logs": [] });
    assert!(validate_sweep_tx_match(
        &tx, 84532, 84532, factory, calldata, 105, 2, &good_tx, &no_log_rc
    )
    .is_err());
    // Insufficient confirmations: latest=100, tx_block=100 -> 1 conf < required 2
    assert!(validate_sweep_tx_match(
        &tx, 84532, 84532, factory, calldata, 100, 2, &good_tx, &good_rc
    )
    .is_err());
    // Reverted receipt
    let rev_rc = serde_json::json!({ "status": "0x0", "to": factory, "transactionHash": tx, "blockNumber": "0x64", "logs": [] });
    assert!(validate_sweep_tx_match(
        &tx, 84532, 84532, factory, calldata, 105, 2, &good_tx, &rev_rc
    )
    .is_err());

    // Full async RPC path over local TCP mock JSON-RPC server
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let gtx = good_tx.clone();
    let grc = good_rc.clone();
    tokio::spawn(async move {
        for _ in 0..4 {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 4096];
            let n = sock.read(&mut buf).await.unwrap();
            let req_str = String::from_utf8_lossy(&buf[..n]);
            let result = if req_str.contains("eth_chainId") {
                serde_json::json!("0x14a34") // 84532
            } else if req_str.contains("eth_blockNumber") {
                serde_json::json!("0x69") // 105 -> 6 confs
            } else if req_str.contains("eth_getTransactionByHash") {
                gtx.clone()
            } else {
                grc.clone()
            };
            let body =
                serde_json::json!({ "jsonrpc": "2.0", "id": 1, "result": result }).to_string();
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = sock.write_all(resp.as_bytes()).await;
        }
    });

    let http = reqwest::Client::new();
    let got = verify_sweep_tx_on_chain(
        &http,
        &[format!("http://{addr}")],
        84532,
        factory,
        calldata,
        &tx,
        2,
    )
    .await
    .unwrap();
    assert_eq!(got, tx);
}

#[tokio::test]
async fn test_p0_2_idempotent_relayer_and_submission_unknown() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let tx = format!("0x{}", "55".repeat(32));
    let idem = "batch-idem-001";
    let secret = "relayer-bearer-secret";
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let tx_clone = tx.clone();

    // 1. 200 OK, 2. retry same tx, 3. 400 DefiniteReject, 4. 503 Ambiguous, 5. dropped socket Ambiguous, 6. 429 Ambiguous (never unlock)
    tokio::spawn(async move {
        for step in 0..6 {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 4096];
            let n = sock.read(&mut buf).await.unwrap();
            let raw = String::from_utf8_lossy(&buf[..n]).to_lowercase();
            if step == 4 {
                drop(sock); // simulate lost reply / network drop after possible broadcast
                continue;
            }
            let resp = match step {
                0 | 1 => {
                    assert!(
                        raw.contains("idempotency-key: batch-idem-001"),
                        "missing Idempotency-Key: {raw}"
                    );
                    assert!(
                        raw.contains("authorization: bearer relayer-bearer-secret"),
                        "missing Bearer auth: {raw}"
                    );
                    let body = format!(r#"{{"txHash":"{tx_clone}"}}"#);
                    format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body)
                }
                2 => {
                    let body = r#"{"error":"invalid calldata"}"#;
                    format!("HTTP/1.1 400 Bad Request\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body)
                }
                5 => {
                    let body = r#"{"error":"rate limited"}"#;
                    format!("HTTP/1.1 429 Too Many Requests\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body)
                }
                _ => {
                    let body = r#"{"error":"upstream rpc timeout"}"#;
                    format!("HTTP/1.1 503 Service Unavailable\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body)
                }
            };
            let _ = sock.write_all(resp.as_bytes()).await;
        }
    });

    let http = reqwest::Client::new();
    let url = format!("http://{addr}/submit");
    let r0 = submit_batch_via_relayer_idempotent(
        &http,
        &url,
        Some(secret),
        idem,
        84532,
        "0x1000000000000000000000000000000000000001",
        "0xde7b4662",
    )
    .await
    .unwrap();
    let r1 = submit_batch_via_relayer_idempotent(
        &http,
        &url,
        Some(secret),
        idem,
        84532,
        "0x1000000000000000000000000000000000000001",
        "0xde7b4662",
    )
    .await
    .unwrap();
    assert_eq!(r0, tx);
    assert_eq!(r1, tx);

    let r2 = submit_batch_via_relayer_idempotent(
        &http,
        &url,
        Some(secret),
        idem,
        84532,
        "0x1000000000000000000000000000000000000001",
        "0xde7b4662",
    )
    .await
    .unwrap_err();
    assert!(
        matches!(r2, RelayerSubmitError::DefiniteReject(_)),
        "expected DefiniteReject, got {r2:?}"
    );

    let r3 = submit_batch_via_relayer_idempotent(
        &http,
        &url,
        Some(secret),
        idem,
        84532,
        "0x1000000000000000000000000000000000000001",
        "0xde7b4662",
    )
    .await
    .unwrap_err();
    assert!(
        matches!(r3, RelayerSubmitError::Ambiguous(_)),
        "expected Ambiguous on 503, got {r3:?}"
    );

    let r4 = submit_batch_via_relayer_idempotent(
        &http,
        &url,
        Some(secret),
        idem,
        84532,
        "0x1000000000000000000000000000000000000001",
        "0xde7b4662",
    )
    .await
    .unwrap_err();
    assert!(
        matches!(r4, RelayerSubmitError::Ambiguous(_)),
        "expected Ambiguous on dropped socket, got {r4:?}"
    );

    let r5 = submit_batch_via_relayer_idempotent(
        &http,
        &url,
        Some(secret),
        idem,
        84532,
        "0x1000000000000000000000000000000000000001",
        "0xde7b4662",
    )
    .await
    .unwrap_err();
    assert!(
        matches!(r5, RelayerSubmitError::Ambiguous(_)),
        "expected Ambiguous on 429, got {r5:?}"
    );

    // Unconfirmed 0x0 receipt MUST fail with insufficient confirmations, NOT "reverted"
    let factory = "0x1000000000000000000000000000000000000001";
    let calldata = "0xde7b4662";
    let unconf_err = validate_sweep_tx_match(
        &tx,
        84532,
        84532,
        factory,
        calldata,
        100,
        2,
        &serde_json::json!({ "hash": tx, "to": factory, "input": calldata }),
        &serde_json::json!({ "status": "0x0", "to": factory, "transactionHash": tx, "blockNumber": "0x64", "logs": [] }),
    )
    .unwrap_err();
    assert!(
        unconf_err.to_string().contains("confirmations"),
        "expected confirmations error before revert, got: {unconf_err}"
    );
    let conf_rev_err = validate_sweep_tx_match(
        &tx,
        84532,
        84532,
        factory,
        calldata,
        102,
        2,
        &serde_json::json!({ "hash": tx, "to": factory, "input": calldata }),
        &serde_json::json!({ "status": "0x0", "to": factory, "transactionHash": tx, "blockNumber": "0x64", "logs": [] }),
    )
    .unwrap_err();
    assert!(
        matches!(conf_rev_err, SweepVerificationError::Reverted),
        "expected reverted error once confirmed, got: {conf_rev_err}"
    );
}

fn sweep_fixture(
    factory: &str,
    tx: &str,
    calldata: &str,
    status: &str,
    counts: [u64; 5],
    log_factory: &str,
) -> (Value, Value) {
    let data = counts.iter().fold(String::new(), |mut acc, count| {
        use std::fmt::Write as _;
        let _ = write!(acc, "{count:064x}");
        acc
    });
    (
        json!({"hash": tx, "to": factory, "input": calldata, "value": "0x0"}),
        json!({
            "status": status,
            "to": factory,
            "transactionHash": tx,
            "blockNumber": "0x64",
            "logs": [{
                "address": log_factory,
                "topics": [BATCH_SWEEP_COMPLETED_TOPIC],
                "data": format!("0x{data}")
            }]
        }),
    )
}

#[test]
fn c8_event_counts_must_match_every_batch_item() {
    let factory = "0x1000000000000000000000000000000000000001";
    let tx = format!("0x{}", "aa".repeat(32));
    let calldata = format!("0xde7b4662{:064x}{:064x}{}", 32u64, 1u64, "00".repeat(320));
    for counts in [
        [2, 1, 0, 0, 0],
        [1, 0, 0, 0, 1],
        [1, 0, 1, 0, 0],
        [1, 1, 0, 1, 0],
        [1, 1, 0, 0, 1],
    ] {
        let (tx_obj, receipt) = sweep_fixture(factory, &tx, &calldata, "0x1", counts, factory);
        assert!(
            validate_sweep_tx_match(
                &tx, 84532, 84532, factory, &calldata, 105, 2, &tx_obj, &receipt,
            )
            .is_err(),
            "accepted invalid event counts {counts:?}"
        );
    }
    let (tx_obj, receipt) = sweep_fixture(factory, &tx, &calldata, "0x1", [1, 1, 0, 0, 0], factory);
    assert!(validate_sweep_tx_match(
        &tx, 84532, 84532, factory, &calldata, 105, 2, &tx_obj, &receipt
    )
    .is_ok());
}

#[test]
fn c8_event_from_another_factory_does_not_confirm_batch() {
    let factory = "0x1000000000000000000000000000000000000001";
    let wrong_factory = "0x2000000000000000000000000000000000000002";
    let tx = format!("0x{}", "ab".repeat(32));
    let calldata = format!("0xde7b4662{:064x}{:064x}{}", 32u64, 1u64, "00".repeat(320));
    let (tx_obj, receipt) = sweep_fixture(
        factory,
        &tx,
        &calldata,
        "0x1",
        [1, 1, 0, 0, 0],
        wrong_factory,
    );
    assert!(validate_sweep_tx_match(
        &tx, 84532, 84532, factory, &calldata, 105, 2, &tx_obj, &receipt
    )
    .is_err());
}

#[test]
fn c8_reused_transaction_hash_is_rejected_by_database_constraint() {
    let migration = include_str!("../../migrations/0004_p0_1_exact_sweep_confirm.sql");
    assert!(migration.contains("CREATE UNIQUE INDEX IF NOT EXISTS uq_sweep_batches_tx_hash"));
    assert!(migration.contains("ON sweep_batches (lower(tx_hash))"));
    assert!(migration.contains("WHERE tx_hash IS NOT NULL"));
}

#[tokio::test]
async fn c8_408_409_and_429_are_ambiguous_relayer_outcomes() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        for (status, reason) in [
            (408, "Request Timeout"),
            (409, "Conflict"),
            (429, "Too Many Requests"),
        ] {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 4096];
            let _ = sock.read(&mut buf).await;
            let body = r#"{"error":"rejected"}"#;
            let response = format!(
                "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = sock.write_all(response.as_bytes()).await;
        }
    });

    let http = reqwest::Client::new();
    for _ in 0..3 {
        let error = submit_batch_via_relayer_idempotent(
            &http,
            &format!("http://{addr}/submit"),
            None,
            "same-batch-id",
            84532,
            "0x1000000000000000000000000000000000000001",
            "0xde7b4662",
        )
        .await
        .unwrap_err();
        assert!(matches!(error, RelayerSubmitError::Ambiguous(_)));
    }
}

#[test]
fn c8_only_a_verified_status_zero_is_a_requeueable_revert() {
    let factory = "0x1000000000000000000000000000000000000001";
    let tx = format!("0x{}", "cd".repeat(32));
    let calldata = format!("0xde7b4662{:064x}{:064x}{}", 32u64, 1u64, "00".repeat(320));
    let (tx_obj, receipt) = sweep_fixture(factory, &tx, &calldata, "0x0", [0, 0, 0, 0, 0], factory);
    assert_eq!(
        validate_sweep_tx_match(&tx, 84532, 84532, factory, &calldata, 105, 2, &tx_obj, &receipt,),
        Err(SweepVerificationError::Reverted)
    );

    let error_receipt = json!({
        "status": "0x1",
        "transactionHash": tx,
        "blockNumber": "0x64",
        "logs": []
    });
    assert!(matches!(
        validate_sweep_tx_match(
            &tx,
            84532,
            84532,
            factory,
            &calldata,
            105,
            2,
            &tx_obj,
            &error_receipt,
        ),
        Err(SweepVerificationError::Other(_))
    ));
}

#[test]
fn c8_relayer_gas_alert_threshold() {
    assert!(relayer_gas_alert(0, 1_000_000_000_000_000));
    assert!(relayer_gas_alert(
        999_999_999_999_999,
        1_000_000_000_000_000
    ));
    assert!(!relayer_gas_alert(
        1_000_000_000_000_000,
        1_000_000_000_000_000
    ));
    assert!(!relayer_gas_alert(u128::MAX, 1_000_000_000_000_000));
    // A zero threshold disables the alert rather than alerting forever.
    assert!(!relayer_gas_alert(0, 0));
}

#[tokio::test]
async fn relayer_422_reason_is_captured_sanitized() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let (mut sock, _) = listener.accept().await.unwrap();
        let mut buf = [0u8; 4096];
        let _ = sock.read(&mut buf).await;
        let body = "{\"error\":\"factory not allowlisted https://internal.example/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\"}";
        let response = format!(
            "HTTP/1.1 422 Unprocessable Entity\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let _ = sock.write_all(response.as_bytes()).await;
    });
    let http = reqwest::Client::new();
    let error = submit_batch_via_relayer_idempotent(
        &http,
        &format!("http://{addr}/submit"),
        None,
        "batch-422",
        84532,
        "0x1000000000000000000000000000000000000001",
        "0xde7b4662",
    )
    .await
    .unwrap_err();
    match error {
        RelayerSubmitError::DefiniteReject(msg) => {
            assert!(msg.contains("422"), "{msg}");
            assert!(msg.contains("factory not allowlisted"), "{msg}");
            assert!(!msg.contains("internal.example"), "{msg}");
        }
        other @ RelayerSubmitError::Ambiguous(_) => panic!("expected definite reject, got {other:?}"),
    }
}

#[test]
fn c8_reconcile_requeues_only_unlanded_tx_and_full_deposits() {
    use super::reconcile::{decide_reconcile, DepositProof, ReconcileAction, TxPresence};
    let full = [DepositProof { gross: 10_000_000, balance: 10_000_000, swept_tx_hash: None }];
    assert_eq!(decide_reconcile(TxPresence::NotFound, &full), ReconcileAction::Requeue);
    assert_eq!(decide_reconcile(TxPresence::NoTxRecorded, &full), ReconcileAction::Requeue);
    // A tx the chain can see, or an unreadable chain, never unlocks payments.
    assert_eq!(decide_reconcile(TxPresence::Pending, &full), ReconcileAction::KeepLocked);
    assert_eq!(decide_reconcile(TxPresence::Landed, &full), ReconcileAction::KeepLocked);
    assert_eq!(decide_reconcile(TxPresence::Unknown, &full), ReconcileAction::KeepLocked);
    // Partially drained deposit: not full, not proven swept.
    let partial = [DepositProof { gross: 10_000_000, balance: 9_999_999, swept_tx_hash: None }];
    assert_eq!(decide_reconcile(TxPresence::NotFound, &partial), ReconcileAction::KeepLocked);
    assert_eq!(decide_reconcile(TxPresence::NotFound, &[]), ReconcileAction::KeepLocked);
}

#[test]
fn c8_reconcile_confirms_external_sweep_only_with_zero_and_swept_event() {
    use super::reconcile::{decide_reconcile, DepositProof, ReconcileAction, TxPresence};
    let ext = format!("0x{}", "ef".repeat(32));
    let swept = [DepositProof { gross: 10_000_000, balance: 0, swept_tx_hash: Some(ext.clone()) }];
    assert_eq!(
        decide_reconcile(TxPresence::NotFound, &swept),
        ReconcileAction::ConfirmExternal { tx_hashes: vec![ext] }
    );
    // Zero balance alone proves nothing (never funded / wrong token read).
    let zero_no_event = [DepositProof { gross: 10_000_000, balance: 0, swept_tx_hash: None }];
    assert_eq!(decide_reconcile(TxPresence::NotFound, &zero_no_event), ReconcileAction::KeepLocked);
    // Event alone with funds still present is not a completed sweep.
    let event_but_full = [DepositProof {
        gross: 10_000_000,
        balance: 10_000_000,
        swept_tx_hash: Some(format!("0x{}", "ef".repeat(32))),
    }];
    assert_eq!(decide_reconcile(TxPresence::Pending, &event_but_full), ReconcileAction::KeepLocked);
}

#[test]
fn c8_swept_event_log_parse_binds_factory_deposit_token_and_gross() {
    use super::reconcile::{parse_swept_log, swept_topic};
    let factory = "0x1000000000000000000000000000000000000001";
    let deposit = "0x2000000000000000000000000000000000000002";
    let token = "0x3000000000000000000000000000000000000003";
    let tx = format!("0x{}", "ab".repeat(32));
    let word = |v: u128| format!("{v:064x}");
    let addr_word = |a: &str| format!("{:0>64}", &a[2..]);
    let log = json!({
        "address": factory,
        "topics": [swept_topic(), format!("0x{}", addr_word(deposit)),
                   format!("0x{}", addr_word("0x4000000000000000000000000000000000000004")),
                   format!("0x{}", addr_word("0x5000000000000000000000000000000000000005"))],
        "data": format!("0x{}{}{}{}{}{}", word(7), addr_word(token), word(10_000_000), word(1_100_000), word(200_000), word(8_700_000)),
        "transactionHash": tx,
        "removed": false,
    });
    assert_eq!(parse_swept_log(&log, factory, deposit, token, 10_000_000), Some(tx.clone()));
    // Wrong factory, wrong deposit, wrong token, short gross, reorged log: no proof.
    assert_eq!(parse_swept_log(&log, token, deposit, token, 10_000_000), None);
    assert_eq!(parse_swept_log(&log, factory, token, token, 10_000_000), None);
    assert_eq!(parse_swept_log(&log, factory, deposit, factory, 10_000_000), None);
    assert_eq!(parse_swept_log(&log, factory, deposit, token, 10_000_001), None);
    let mut removed = log.clone();
    removed["removed"] = json!(true);
    assert_eq!(parse_swept_log(&removed, factory, deposit, token, 10_000_000), None);
}

#[tokio::test]
async fn c8_db_backed_reconcile_transitions_are_once_only() {
    use sqlx::Row as _;
    let url = std::env::var("SWEEPROUTE_TEST_DATABASE_URL").expect(
        "SWEEPROUTE_TEST_DATABASE_URL must point at a scratch Postgres (CI service); \
         C8.E4 reconcile proof must not silently skip",
    );
    let db_name = url.split('?').next().and_then(|u| u.rsplit('/').next()).unwrap_or_default();
    assert!(db_name.contains("test"), "refusing to truncate a non-test database");
    let db = NodeDb::connect(&url, 4).await.expect("connect scratch db");
    db.migrate().await.expect("migrate scratch db");
    let pool = db.test_pool();
    sqlx::query(
        "TRUNCATE webhook_deliveries, sweep_items, sweep_batches, payments, \
                  deposit_addresses, projects, tenants, audit_logs CASCADE",
    )
    .execute(pool)
    .await
    .expect("truncate scratch db");
    let (tenant, project) = (Uuid::new_v4(), Uuid::new_v4());
    sqlx::query("INSERT INTO tenants (id, name, mode) VALUES ($1,'c8e4','hybrid')")
        .bind(tenant).execute(pool).await.expect("tenant");
    sqlx::query(
        "INSERT INTO projects (id, tenant_id, name, recipient_address, webhook_secret, api_key_hash) \
         VALUES ($1,$2,'c8e4','0x4444444444444444444444444444444444444444','test-secret','test-hash')",
    )
    .bind(project).bind(tenant).execute(pool).await.expect("project");

    // Two stuck batches, each with one complete payment locked to it.
    let mut batches = Vec::new();
    for (status, tx) in [
        ("submitted", Some(format!("0x{}", "aa".repeat(32)))),
        ("submission_unknown", None),
    ] {
        let (deposit_id, payment, batch) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
        sqlx::query(
            "INSERT INTO deposit_addresses (id, project_id, chain_id, order_id, order_id_bytes32, salt, \
                                            recipient_address, operator_collector, deposit_address, token_address) \
             VALUES ($1,$2,84532,$3,'0x00','0x00','0x4444444444444444444444444444444444444444', \
                     '0x3333333333333333333333333333333333333333', \
                     '0x2000000000000000000000000000000000000002', \
                     '0x3000000000000000000000000000000000000003')",
        )
        .bind(deposit_id).bind(project).bind(batch.to_string())
        .execute(pool).await.expect("deposit");
        sqlx::query(
            "INSERT INTO sweep_batches (id, tenant_id, chain_id, status, tx_hash, item_count, total_gross) \
             VALUES ($1,$2,84532,$3,$4,1,'10000000')",
        )
        .bind(batch).bind(tenant).bind(status).bind(tx)
        .execute(pool).await.expect("batch");
        sqlx::query(
            "INSERT INTO payments (id, project_id, deposit_address_id, chain_id, token_address, token_symbol, \
                                   token_decimals, base_amount, expected_amount, received_amount, fee_payer_mode, \
                                   status, sweep_batch_id, expires_at) \
             VALUES ($1,$2,$3,84532,'0x3000000000000000000000000000000000000003','USDC',6,'10000000','10000000', \
                     '10000000','merchant_absorbs','complete',$4, now() + interval '1 hour')",
        )
        .bind(payment).bind(project).bind(deposit_id).bind(batch)
        .execute(pool).await.expect("payment");
        sqlx::query(
            "INSERT INTO sweep_items (id, batch_id, payment_id, deposit_address_id, chain_id, token_address, gross_amount) \
             VALUES ($1,$2,$3,$4,84532,'0x3000000000000000000000000000000000000003','10000000')",
        )
        .bind(Uuid::new_v4()).bind(batch).bind(payment).bind(deposit_id)
        .execute(pool).await.expect("item");
        batches.push((batch, payment));
    }

    // External sweep confirm: once only, swept_at set, one webhook.
    let ext = vec![format!("0x{}", "ef".repeat(32))];
    assert!(db.confirm_external_sweep(tenant, batches[0].0, &ext).await.expect("confirm external"));
    assert!(!db.confirm_external_sweep(tenant, batches[0].0, &ext).await.expect("confirm again"));
    let row = sqlx::query(
        "SELECT b.status, b.external_tx_hash, p.swept_at IS NOT NULL AS swept \
         FROM sweep_batches b JOIN payments p ON p.sweep_batch_id = b.id WHERE b.id = $1",
    )
    .bind(batches[0].0).fetch_one(pool).await.expect("confirmed row");
    assert_eq!(row.get::<String, _>("status"), "confirmed");
    assert_eq!(row.get::<Option<String>, _>("external_tx_hash"), Some(ext[0].clone()));
    assert!(row.get::<bool, _>("swept"));
    let hooks: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM webhook_deliveries WHERE event_type = 'sweep.confirmed'",
    )
    .fetch_one(pool).await.expect("webhook count");
    assert_eq!(hooks, 1, "exactly one sweep.confirmed webhook");

    // Unlanded requeue: once only, payment unlocked.
    assert!(db.requeue_unlanded_batch(tenant, batches[1].0, "proof").await.expect("requeue"));
    assert!(!db.requeue_unlanded_batch(tenant, batches[1].0, "proof").await.expect("requeue again"));
    let unlocked: bool = sqlx::query_scalar(
        "SELECT sweep_batch_id IS NULL FROM payments WHERE id = $1",
    )
    .bind(batches[1].1).fetch_one(pool).await.expect("payment row");
    assert!(unlocked);
}
