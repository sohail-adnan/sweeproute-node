use super::*;
use serde_json::{json, Value};

fn sweep_fixture(
    factory: &str,
    tx: &str,
    calldata: &str,
    status: &str,
    counts: [u64; 5],
    log_factory: &str,
) -> (Value, Value) {
    let data = counts
        .iter()
        .map(|count| format!("{count:064x}"))
        .collect::<String>();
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

#[cfg(test)]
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
        let (tx_obj, receipt) =
            sweep_fixture(factory, &tx, &calldata, "0x1", counts, factory);
        assert!(
            validate_sweep_tx_match(
                &tx,
                84532,
                84532,
                factory,
                &calldata,
                105,
                2,
                &tx_obj,
                &receipt,
            )
            .is_err(),
            "accepted invalid event counts {counts:?}"
        );
    }
    let (tx_obj, receipt) =
        sweep_fixture(factory, &tx, &calldata, "0x1", [1, 1, 0, 0, 0], factory);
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
    let (tx_obj, receipt) =
        sweep_fixture(factory, &tx, &calldata, "0x1", [1, 1, 0, 0, 0], wrong_factory);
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
    let (tx_obj, receipt) =
        sweep_fixture(factory, &tx, &calldata, "0x0", [0, 0, 0, 0, 0], factory);
    assert_eq!(
        validate_sweep_tx_match(
            &tx,
            84532,
            84532,
            factory,
            &calldata,
            105,
            2,
            &tx_obj,
            &receipt,
        ),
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
