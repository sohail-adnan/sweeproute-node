//! Email outbox tests: template rendering, and a real drain
//! against a local test SMTP server (plain, loopback only)
//! plus the scratch Postgres the CI service provides.

use std::sync::{Arc, Mutex};

use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;

use super::{drain_outbox, render_template, EmailSender, ProviderDocument};
use crate::db::{EmailOutboxRecord, NodeDb};
use uuid::Uuid;

fn record(template: &str, params: serde_json::Value) -> EmailOutboxRecord {
    EmailOutboxRecord {
        id: Uuid::new_v4(),
        template: template.to_string(),
        recipient: "merchant@test.local".to_string(),
        params,
        attempts: 1,
        created_at: time::OffsetDateTime::now_utc(),
    }
}

#[test]
fn payment_received_template_renders_subject_and_amount() {
    let (subject, body) = render_template(&record(
        "payment_received",
        serde_json::json!({
            "orderId": "order-7", "invoiceId": "inv-9",
            "amount": "100.50", "currency": "INR", "rail": "upi",
        }),
    ))
    .expect("render");
    assert_eq!(subject, "Payment received: order-7");
    assert!(body.contains("100.50 INR"), "{body}");
    assert!(body.contains("inv-9"), "{body}");
}

#[test]
fn allowance_low_template_renders_wallet_and_remaining() {
    let (subject, body) = render_template(&record(
        "allowance_low",
        serde_json::json!({
            "walletId": "op-main-base", "remainingMinor": "1200", "capMinor": "1000000",
        }),
    ))
    .expect("render");
    assert_eq!(subject, "Fee allowance low: op-main-base");
    assert!(body.contains("1200 minor units"), "{body}");
}

#[test]
fn password_reset_template_carries_code_path_and_expiry() {
    let (subject, body) = render_template(&record(
        "password_reset",
        serde_json::json!({
            "token": "reset-code-123",
            "resetPath": "/forgot-password?token=reset-code-123",
            "expiresMinutes": "60",
        }),
    ))
    .expect("render");
    assert_eq!(subject, "Reset your SweepRoute password");
    assert!(body.contains("reset-code-123"), "{body}");
    assert!(
        body.contains("/forgot-password?token=reset-code-123"),
        "{body}"
    );
    assert!(body.contains("60 minutes"), "{body}");
}

#[test]
fn unknown_template_and_bad_recipient_are_build_errors() {
    assert!(render_template(&record("invoice_created", serde_json::json!({}))).is_err());
    let mut bad = record("payment_received", serde_json::json!({}));
    bad.recipient = "not-an-address".to_string();
    assert!(render_template(&bad).is_err());
}

/// A minimal SMTP test server on loopback: speaks just enough
/// protocol for a real lettre send, and captures DATA payloads.
async fn start_test_smtp() -> (u16, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind smtp");
    let port = listener.local_addr().expect("addr").port();
    let captured = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&captured);
    tokio::spawn(async move {
        while let Ok((socket, _)) = listener.accept().await {
            let sink = Arc::clone(&sink);
            tokio::spawn(async move {
                let (reader, mut writer) = socket.into_split();
                let mut lines = BufReader::new(reader).lines();
                let _ = writer.write_all(b"220 test server\r\n").await;
                let mut data = String::new();
                let mut in_data = false;
                while let Ok(Some(line)) = lines.next_line().await {
                    if in_data {
                        if line == "." {
                            in_data = false;
                            sink.lock().expect("capture lock").push(data.clone());
                            data.clear();
                            let _ = writer.write_all(b"250 queued\r\n").await;
                        } else {
                            data.push_str(&line);
                            data.push('\n');
                        }
                        continue;
                    }
                    let upper = line.to_ascii_uppercase();
                    let reply: &[u8] = if upper.starts_with("EHLO") || upper.starts_with("HELO") {
                        b"250-test\r\n250 AUTH PLAIN\r\n"
                    } else if upper.starts_with("AUTH") {
                        b"235 authenticated\r\n"
                    } else if upper.starts_with("MAIL") || upper.starts_with("RCPT") {
                        b"250 ok\r\n"
                    } else if upper.starts_with("DATA") {
                        in_data = true;
                        b"354 go ahead\r\n"
                    } else if upper.starts_with("QUIT") {
                        let _ = writer.write_all(b"221 bye\r\n").await;
                        break;
                    } else {
                        b"250 ok\r\n"
                    };
                    if writer.write_all(reply).await.is_err() {
                        break;
                    }
                }
            });
        }
    });
    (port, captured)
}

fn sender_for(port: u16) -> EmailSender {
    let document = ProviderDocument {
        host: "127.0.0.1".to_string(),
        port,
        username: "outbox@test.local".to_string(),
        password: "test-provider-password".to_string(),
        from_address: "alerts@test.local".to_string(),
        from_name: None,
        tls: "none".to_string(),
    };
    EmailSender::from_document(&document).expect("sender")
}

fn test_db_url() -> String {
    std::env::var("SWEEPROUTE_TEST_DATABASE_URL").expect(
        "SWEEPROUTE_TEST_DATABASE_URL must point at a scratch Postgres (CI service); \
         email outbox drain tests must not silently skip",
    )
}

#[tokio::test]
async fn drain_sends_queued_rows_and_marks_them_sent() {
    let url = test_db_url();
    let suffix = format!("email_outbox_{}", Uuid::new_v4().simple());
    let db = NodeDb::connect_isolated_test_db(&url, &suffix).await;
    db.migrate().await.expect("migrate");
    db.enqueue_email(
        "payment_received",
        "merchant@test.local",
        serde_json::json!({
            "orderId": "order-7", "invoiceId": "inv-9",
            "amount": "100.50", "currency": "INR", "rail": "upi",
        }),
    )
    .await
    .expect("enqueue payment email");
    db.enqueue_email(
        "allowance_low",
        "operator@test.local",
        serde_json::json!({
            "walletId": "op-main-base", "remainingMinor": "1200", "capMinor": "1000000",
        }),
    )
    .await
    .expect("enqueue allowance email");

    let (port, captured) = start_test_smtp().await;
    let sent = drain_outbox(&db, &sender_for(port), 25)
        .await
        .expect("drain");
    assert_eq!(sent, 2);
    assert_eq!(db.count_pending_email().await.expect("pending"), 0);
    let messages = captured.lock().expect("capture lock").clone();
    assert_eq!(messages.len(), 2, "server received both: {messages:?}");
    assert!(messages
        .iter()
        .any(|m| m.contains("Payment received: order-7")));
    assert!(messages
        .iter()
        .any(|m| m.contains("Fee allowance low: op-main-base")));
    // The provider password must never appear in a sent message
    // or (by construction of the category-only errors) a row.
    assert!(messages
        .iter()
        .all(|m| !m.contains("test-provider-password")));
}

#[tokio::test]
async fn drain_failure_keeps_rows_pending_and_returns_the_error() {
    let url = test_db_url();
    let suffix = format!("email_fail_{}", Uuid::new_v4().simple());
    let db = NodeDb::connect_isolated_test_db(&url, &suffix).await;
    db.migrate().await.expect("migrate");
    db.enqueue_email(
        "payment_received",
        "merchant@test.local",
        serde_json::json!({ "orderId": "order-8" }),
    )
    .await
    .expect("enqueue");
    // Port 1 on loopback refuses connections: the send must
    // fail, the job must see the failure, and the row must stay
    // pending for the retry — never a fake success.
    let result = drain_outbox(&db, &sender_for(1), 25).await;
    assert!(result.is_err(), "unreachable provider must error");
    assert_eq!(db.count_pending_email().await.expect("pending"), 1);
    let rows = db.claim_email_outbox(1).await.expect("claim");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].attempts, 2, "failed attempt was recorded");
}
