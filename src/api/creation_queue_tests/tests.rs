//! Clause C43 HTTP proofs: the invoice-creation waiting queue.
//!
//! The queue's own timing behaviour (a 90-creation burst granted
//! inside the deadline, caps refusing under flood) is proven in the
//! unit tests in `src/api/creation_queue.rs`. These tests prove the
//! wire contract: a creation that waits and still finds no slot is
//! a 429 carrying `Retry-After`; with the queue disabled the same
//! refusal is the plain 429 the node has always sent; and the
//! sensitive-auth limiter never waits, even with a live queue.

use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::json;

use super::{start_test_server, test_state};
use crate::api::creation_queue::CreationWaitQueue;
use crate::api::{NodeState, RateLimiter, SENSITIVE_AUTH_MAX_ATTEMPTS, SENSITIVE_AUTH_WINDOW_SECS};
use crate::auth::sha256_hex;

const API_KEY: &str = "sr_live_creation_queue_test";

/// `test_state` with a live creation-waiting queue (C43) in place of
/// the disabled one: the queue tests pass the wait bounds they need.
fn test_state_with_creation_queue(
    rate_limiter: RateLimiter,
    sensitive_auth_rate_limiter: RateLimiter,
    session_secret: Vec<u8>,
    creation_queue: CreationWaitQueue,
) -> (Arc<NodeState>, std::path::PathBuf) {
    let (mut state, secrets_dir) =
        test_state(rate_limiter, sensitive_auth_rate_limiter, session_secret);
    Arc::get_mut(&mut state)
        .expect("unique test state")
        .creation_queue = Arc::new(creation_queue);
    (state, secrets_dir)
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system time")
        .as_secs()
}

/// A creation limiter whose single slot for the test key is spent.
fn spent_creation_limiter() -> RateLimiter {
    let mut limiter = RateLimiter::new(1, 60);
    let key = format!("apikey:{}", &sha256_hex(API_KEY)[..12]);
    assert!(limiter.allow(&key, now_secs()));
    limiter
}

fn fresh_sensitive_limiter() -> RateLimiter {
    RateLimiter::new(SENSITIVE_AUTH_MAX_ATTEMPTS, SENSITIVE_AUTH_WINDOW_SECS)
}

/// With a live queue, a creation in a full window waits out its
/// bounded wait and is then refused with a `Retry-After` header
/// carrying the core-reported seconds to the next slot.
#[tokio::test]
async fn c43_creation_refusal_after_wait_carries_retry_after() {
    let queue = CreationWaitQueue::new(Duration::from_millis(300), 100, 1000);
    let (state, secrets_dir) = test_state_with_creation_queue(
        spent_creation_limiter(),
        fresh_sensitive_limiter(),
        vec![0; 32],
        queue,
    );
    let (base, server) = start_test_server(state).await;
    let client = reqwest::Client::new();
    let started = Instant::now();
    let response = client
        .post(format!("{base}/api/v1/invoices"))
        .header("X-API-Key", API_KEY)
        .json(&json!({"chainId": 84532, "orderId": "queue-wait", "baseAmount": "1"}))
        .send()
        .await
        .expect("HTTP request");
    let elapsed = started.elapsed();
    assert_eq!(response.status(), reqwest::StatusCode::TOO_MANY_REQUESTS);
    // It waited (the bounded wait is 300 ms), it did not refuse at
    // once like the old hard refusal.
    assert!(
        elapsed >= Duration::from_millis(200),
        "creation returned in {elapsed:?}, before its wait ran out"
    );
    let retry_after = response
        .headers()
        .get(reqwest::header::RETRY_AFTER)
        .expect("Retry-After header on a waited refusal")
        .to_str()
        .expect("Retry-After value")
        .parse::<u64>()
        .expect("Retry-After is whole seconds");
    assert!(
        (1..=60).contains(&retry_after),
        "Retry-After {retry_after} inside the 60-second window"
    );
    server.abort();
    std::fs::remove_dir_all(secrets_dir).expect("remove test secret directory");
}

/// With the queue disabled (the `test_state` default), the same
/// full window refuses at once with the plain 429 and no
/// `Retry-After`: the pre-C43 wire behaviour, unchanged.
#[tokio::test]
async fn c43_disabled_queue_keeps_plain_hard_refusal() {
    let (state, secrets_dir) = test_state(
        spent_creation_limiter(),
        fresh_sensitive_limiter(),
        vec![0; 32],
    );
    let (base, server) = start_test_server(state).await;
    let client = reqwest::Client::new();
    let started = Instant::now();
    let response = client
        .post(format!("{base}/api/v1/invoices"))
        .header("X-API-Key", API_KEY)
        .json(&json!({"chainId": 84532, "orderId": "queue-off", "baseAmount": "1"}))
        .send()
        .await
        .expect("HTTP request");
    assert_eq!(response.status(), reqwest::StatusCode::TOO_MANY_REQUESTS);
    assert!(started.elapsed() < Duration::from_millis(200));
    assert!(
        response
            .headers()
            .get(reqwest::header::RETRY_AFTER)
            .is_none(),
        "a disabled queue sends no Retry-After"
    );
    server.abort();
    std::fs::remove_dir_all(secrets_dir).expect("remove test secret directory");
}

/// The sensitive-auth limiter never waits: even with a live queue
/// set to wait five seconds, a refused login answers at once with
/// the plain 429 and no `Retry-After`.
#[tokio::test]
async fn c43_sensitive_auth_refusal_never_waits() {
    let mut sensitive = fresh_sensitive_limiter();
    for _ in 0..SENSITIVE_AUTH_MAX_ATTEMPTS {
        assert!(sensitive.allow("auth:login:admin@example.com", now_secs()));
    }
    let queue = CreationWaitQueue::new(Duration::from_secs(5), 100, 1000);
    let (state, secrets_dir) =
        test_state_with_creation_queue(RateLimiter::new(60, 60), sensitive, vec![0; 32], queue);
    let (base, server) = start_test_server(state).await;
    let client = reqwest::Client::new();
    let started = Instant::now();
    let response = client
        .post(format!("{base}/api/auth/login"))
        .json(&json!({"email": "admin@example.com", "password": "StrongPassword123!"}))
        .send()
        .await
        .expect("HTTP request");
    assert_eq!(response.status(), reqwest::StatusCode::TOO_MANY_REQUESTS);
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "auth refusal waited: {:?}",
        started.elapsed()
    );
    assert!(
        response
            .headers()
            .get(reqwest::header::RETRY_AFTER)
            .is_none(),
        "an auth refusal sends no Retry-After"
    );
    server.abort();
    std::fs::remove_dir_all(secrets_dir).expect("remove test secret directory");
}
