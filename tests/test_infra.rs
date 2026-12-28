//! Test infrastructure proof (dev-dependencies only; nothing in
//! this file or its crates reaches the shipped binary).
//!
//! Two halves of the foundation test-infra packet:
//!
//! - `wiremock` runs a real local HTTP stub server, so tests for
//!   outbound HTTP callers can assert on the exact request and
//!   serve a canned reply without any network or hand-rolled
//!   stub server code.
//! - `testcontainers` starts a real container for tests that
//!   need one. That test is `#[ignore]`d: it needs a Docker
//!   daemon, which CI runners for this repo do not guarantee, so
//!   it runs only when a developer asks for it by name
//!   (`cargo test --test test_infra -- --ignored`). The wiremock
//!   half runs everywhere, including CI.
//!
//! Split note: `proptest` and `insta` from the planned
//! test-infra row are not in this packet; they land separately
//! if a packet needs them.

use testcontainers::core::WaitFor;
use testcontainers::runners::AsyncRunner;
use testcontainers::{GenericImage, ImageExt};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

#[tokio::test]
async fn wiremock_serves_the_stubbed_reply_and_counts_the_hit() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/health"))
        .respond_with(ResponseTemplate::new(200).set_body_string("ok"))
        .expect(1)
        .mount(&server)
        .await;

    let reply = reqwest::get(format!("{}/health", server.uri()))
        .await
        .expect("stub server must answer");
    assert_eq!(reply.status(), 200);
    assert_eq!(reply.text().await.expect("body must read"), "ok");
    server.verify().await;
}

#[tokio::test]
async fn wiremock_unmatched_paths_get_the_library_404() {
    let server = MockServer::start().await;
    let reply = reqwest::get(format!("{}/nothing-here", server.uri()))
        .await
        .expect("stub server must answer");
    assert_eq!(reply.status(), 404);
}

#[tokio::test]
#[ignore = "needs a Docker daemon; run with cargo test -- --ignored"]
async fn testcontainers_starts_a_real_postgres() {
    let container = GenericImage::new("postgres", "16-alpine")
        .with_wait_for(WaitFor::message_on_stderr(
            "database system is ready to accept connections",
        ))
        .with_env_var("POSTGRES_HOST_AUTH_METHOD", "trust")
        .start()
        .await
        .expect("postgres container must start");
    let port = container
        .get_host_port_ipv4(5432)
        .await
        .expect("container must publish its postgres port");
    assert!(port > 0);
}
