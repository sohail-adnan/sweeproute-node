use super::*;

#[test]
fn ssrf_guard_blocks_internal_and_metadata_urls() {
    assert!(!is_safe_webhook_url("http://127.0.0.1:8080/hook"));
    assert!(!is_safe_webhook_url("http://localhost/hook"));
    assert!(!is_safe_webhook_url(
        "http://169.254.169.254/latest/meta-data"
    ));
    assert!(!is_safe_webhook_url("http://10.0.0.1/internal"));
    assert!(!is_safe_webhook_url("http://192.168.1.5/admin"));
    assert!(!is_safe_webhook_url("http://[::1]/hook"));
    assert!(!is_safe_webhook_url("file:///etc/passwd"));
    assert!(is_safe_webhook_url(
        "https://merchant.example.com/webhooks/sweeproute"
    ));
}

#[test]
fn test_webhook_dns_rebinding_refused() {
    let rebind_loopback: IpAddr = "127.0.0.1".parse().unwrap();
    let rebind_meta: IpAddr = "169.254.169.254".parse().unwrap();
    let rebind_priv: IpAddr = "10.0.0.5".parse().unwrap();
    let rebind_cgnat: IpAddr = "100.64.0.1".parse().unwrap();
    let rebind_v4_mapped: IpAddr = "::ffff:127.0.0.1".parse().unwrap();
    let rebind_v6_ll: IpAddr = "fe80::1".parse().unwrap();
    let rebind_doc_v4: IpAddr = "192.0.2.1".parse().unwrap();
    let rebind_doc_v6: IpAddr = "2001:db8::1".parse().unwrap();
    let rebind_bench: IpAddr = "198.18.0.1".parse().unwrap();
    let rebind_mcast: IpAddr = "224.0.0.1".parse().unwrap();
    let public_ip: IpAddr = "93.184.216.34".parse().unwrap();
    assert!(!validate_resolved_ips(&[public_ip, rebind_loopback]));
    assert!(!validate_resolved_ips(&[rebind_meta]));
    assert!(!validate_resolved_ips(&[rebind_priv]));
    assert!(!validate_resolved_ips(&[rebind_cgnat]));
    assert!(!validate_resolved_ips(&[rebind_v4_mapped]));
    assert!(!validate_resolved_ips(&[rebind_v6_ll]));
    assert!(!validate_resolved_ips(&[rebind_doc_v4]));
    assert!(!validate_resolved_ips(&[rebind_doc_v6]));
    assert!(!validate_resolved_ips(&[rebind_bench]));
    assert!(!validate_resolved_ips(&[rebind_mcast]));
    assert!(!validate_resolved_ips(&[]));
    assert!(validate_resolved_ips(&[public_ip]));
}

#[test]
fn test_p0_7_ip_pinning_and_special_ranges() {
    // HTTPS required by default (plain http blocked unless explicit dev/testnet opt-in)
    assert!(!is_safe_webhook_url_with_policy(
        "http://merchant.example.com/hook",
        false
    ));
    assert!(is_safe_webhook_url_with_policy(
        "http://merchant.example.com/hook",
        true
    ));
    assert!(is_safe_webhook_url_with_policy(
        "https://merchant.example.com/hook",
        false
    ));
    // Credentials in URL rejected
    assert!(!is_safe_webhook_url_with_policy(
        "https://user:pass@merchant.example.com/hook",
        false
    ));
    // Special IP literals, transition prefixes, trailing-dot names, and shorthand/hex/octal IPv4 rejected even on https://
    for blocked in [
        "https://[::ffff:127.0.0.1]/hook",
        "https://[::ffff:10.0.0.1]/hook",
        "https://[::127.0.0.1]/hook",
        "https://[::10.0.0.1]/hook",
        "https://[64:ff9b::7f00:1]/hook",
        "https://[64:ff9b:1::1]/hook",
        "https://[2002:7f00:0001::1]/hook",
        "https://[2001:0000:4136:e378:8000:63bf:3fff:fdd2]/hook",
        "https://[100::1]/hook",
        "https://[fe80::1]/hook",
        "https://100.64.0.1/hook",
        "https://198.18.0.1/hook",
        "https://203.0.113.5/hook",
        "https://224.0.0.1/hook",
        "https://localhost./hook",
        "https://metadata.google.internal./hook",
        "https://127.1/hook",
        "https://0177.0.0.1/hook",
        "https://0x7f000001/hook",
        "https://2130706433/hook",
    ] {
        assert!(
            !is_safe_webhook_url_with_policy(blocked, false),
            "must block {blocked}"
        );
    }
    // Public IPv6-literal HTTPS URL MUST be accepted.
    let pub_v6_url = "https://[2606:2800:220:1:248:1893:25c8:1946]/hook";
    assert!(
        is_safe_webhook_url_with_policy(pub_v6_url, false),
        "must allow public IPv6 literal"
    );
    assert!(is_safe_ip(
        "2606:2800:220:1:248:1893:25c8:1946".parse().unwrap()
    ));
    assert!(!is_safe_webhook_url("http://merchant.example.com/hook"));

    // Live TCP E2E proof: cached pinned client hits the pinned socket address directly
    // without re-resolving DNS (`rebind.invalid`), reuses cache entry, and refuses 302 redirects.
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let (_, v6_addrs) = resolve_and_pin_webhook_url(pub_v6_url).await.unwrap();
        assert_eq!(v6_addrs.len(), 1);
        assert_eq!(v6_addrs[0].port(), 443);

        let target = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let target_addr = target.local_addr().unwrap();
        let redirect_sink = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let sink_addr = redirect_sink.local_addr().unwrap();

        let hit_flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let hit_clone = hit_flag.clone();
        tokio::spawn(async move {
          for _ in 0..2 {
            if let Ok((mut sock, _)) = target.accept().await {
                let mut buf = [0u8; 2048];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let raw = String::from_utf8_lossy(&buf[..n]).to_lowercase();
                assert!(raw.contains("host: rebind.invalid"), "Host header must preserve hostname: {raw}");
                let resp = format!(
                    "HTTP/1.1 302 Found\r\nLocation: http://{sink_addr}/stolen\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                );
                let _ = sock.write_all(resp.as_bytes()).await;
                hit_clone.store(true, std::sync::atomic::Ordering::SeqCst);
            }
          }
        });

        let sink_hit = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let sink_clone = sink_hit.clone();
        tokio::spawn(async move {
            if let Ok((_sock, _)) = redirect_sink.accept().await {
                sink_clone.store(true, std::sync::atomic::Ordering::SeqCst);
            }
        });

        let before_cache = pinned_client_cache_len();
        let client = get_or_build_pinned_client("rebind.invalid", &[target_addr]).unwrap();
        let after_first = pinned_client_cache_len();
        let cached = get_or_build_pinned_client("rebind.invalid.", &[target_addr]).unwrap();
        assert_eq!(pinned_client_cache_len(), after_first, "trailing-dot alias must hit same cache entry");
        assert!(after_first >= before_cache);

        let resp = client
            .post(format!("http://rebind.invalid:{}/hook", target_addr.port()))
            .body("{}")
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status().as_u16(), 302);
        // Server sets hit_flag after write_all; poll briefly (race).
        for _ in 0..100 {
            if hit_flag.load(std::sync::atomic::Ordering::SeqCst) { break; }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        assert!(hit_flag.load(std::sync::atomic::Ordering::SeqCst));
        // Regression: the cached client must also pin the trailing-dot
        // URL form. Before the fix the cache key stripped the dot but
        // the DNS override did not, so this request re-resolved DNS
        // (rebind.invalid has no DNS) instead of hitting the pin.
        assert_eq!(normalize_webhook_host("Rebind.INVALID."), "rebind.invalid");
        let resp_dot = cached
            .post(format!("http://rebind.invalid.:{}/hook", target_addr.port()))
            .body("{}")
            .send()
            .await
            .unwrap();
        assert_eq!(resp_dot.status().as_u16(), 302);
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        assert!(!sink_hit.load(std::sync::atomic::Ordering::SeqCst), "302 redirect MUST NOT be followed");
    });
}

#[test]
fn c_core_ssrf_stricter_than_pre_core_node_copy() {
    // Documented core fix (CORE-3 mismatch log): the pre-core node copy
    // allowed IPv4-mapped/compatible forms wrapping a public IPv4 and
    // lacked single-label/internal-TLD, IETF-special, 3fff and
    // 192.88.99 exclusions. Core blocks all of them, fail-closed.
    for blocked in [
        "https://[::ffff:93.184.216.34]/hook",
        "https://[::93.184.216.34]/hook",
        "https://metadata/hook",
        "https://host.corp/hook",
        "https://host.onion/hook",
        "https://bad_host.example.com/hook",
        "https://[2001:2::1]/hook",
        "https://[3fff::1]/hook",
        "https://[5f00::1]/hook",
        "https://192.88.99.1/hook",
    ] {
        assert!(
            !is_safe_webhook_url_with_policy(blocked, false),
            "must block {blocked}"
        );
    }
    assert!(!is_safe_ip("::ffff:93.184.216.34".parse().unwrap()));
    assert!(is_safe_webhook_url_with_policy(
        "https://merchant.example.com/hook",
        false
    ));
}

#[test]
fn signature_header_is_deterministic_and_formatted() {
    let sig = sign_webhook(
        b"whsec_test",
        1_700_000_000,
        br#"{"event":"payment.complete"}"#,
    );
    // Golden HMAC-SHA256 vector: byte-identical to the pre-core node copy.
    assert_eq!(
        sig,
        "t=1700000000,v1=d2b4e5b262214cdd446377248e1f63eff03699cf5fd0b0a559c72af0b132ff80"
    );
}

#[test]
fn test_transient_dns_failures_are_retried_but_ssrf_blocks_are_terminal() {
    assert!(is_retryable_dns_failure("DNS resolution timed out"));
    assert!(is_retryable_dns_failure(
        "DNS resolution failed: temporary failure"
    ));
    assert!(!is_retryable_dns_failure(
        "DNS resolved to blocked/special/empty IP list"
    ));
    assert!(!is_retryable_dns_failure(
        "blocked unsafe literal IP 127.0.0.1"
    ));
}

#[test]
fn test_webhook_signature_verify_rejects_tamper_and_stale() {
    let body = br#"{"event":"payment.complete","paymentId":"p1"}"#;
    let sig = sign_webhook(b"whsec_test", 1_700_000_000, body);
    assert!(verify_webhook(
        b"whsec_test",
        &sig,
        body,
        1_700_000_100,
        300
    ));
    assert!(verify_webhook(
        b"whsec_test",
        &sig,
        body,
        1_700_000_000 + 300,
        300
    ));
    assert!(verify_webhook(
        b"whsec_test",
        &sig,
        body,
        1_700_000_000 - 300,
        300
    ));
    assert!(!verify_webhook(
        b"whsec_test",
        &sig,
        br#"{"event":"payment.complete","paymentId":"p2"}"#,
        1_700_000_100,
        300
    ));
    assert!(!verify_webhook(
        b"whsec_other",
        &sig,
        body,
        1_700_000_100,
        300
    ));
    assert!(!verify_webhook(
        b"whsec_test",
        &sig,
        body,
        1_700_000_000 + 301,
        300
    ));
    assert!(!verify_webhook(
        b"whsec_test",
        &sig,
        body,
        1_700_000_000 - 301,
        300
    ));
    assert!(!verify_webhook(
        b"whsec_test",
        "garbage",
        body,
        1_700_000_100,
        300
    ));
}

#[tokio::test]
async fn c20_webhook_hmac_verification_behaves_over_http() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let receiver = tokio::spawn(async move {
        for _ in 0..2 {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = Vec::new();
            let mut buf = [0u8; 1024];
            let (header_end, content_length) = loop {
                let n = socket.read(&mut buf).await.unwrap();
                assert!(n > 0, "request ended before headers");
                request.extend_from_slice(&buf[..n]);
                if let Some(end) = request.windows(4).position(|w| w == b"\r\n\r\n") {
                    let headers = String::from_utf8_lossy(&request[..end]).to_ascii_lowercase();
                    let length = headers
                        .lines()
                        .find_map(|line| line.strip_prefix("content-length: "))
                        .and_then(|n| n.parse::<usize>().ok())
                        .expect("content length");
                    break (end + 4, length);
                }
            };
            while request.len() < header_end + content_length {
                let n = socket.read(&mut buf).await.unwrap();
                assert!(n > 0, "request ended before body");
                request.extend_from_slice(&buf[..n]);
            }
            let headers = String::from_utf8_lossy(&request[..header_end]).to_ascii_lowercase();
            let signature = headers
                .lines()
                .find_map(|line| line.strip_prefix("x-sweeproute-signature: "))
                .expect("signature header");
            let timestamp = signature
                .strip_prefix("t=")
                .and_then(|value| value.split_once(",v1="))
                .and_then(|(ts, _)| ts.parse::<u64>().ok())
                .expect("signature timestamp");
            let body = &request[header_end..header_end + content_length];
            let status = if verify_webhook(b"whsec_http_test", signature, body, timestamp, 300) {
                "200 OK"
            } else {
                "401 Unauthorized"
            };
            socket
                .write_all(
                    format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                        .as_bytes(),
                )
                .await
                .unwrap();
        }
    });
    let body = br#"{"event":"payment.complete","paymentId":"p1"}"#;
    let timestamp = 1_700_000_000;
    let signature = sign_delivery_signature(b"whsec_http_test", timestamp, body);
    let response = reqwest::Client::new()
        .post(format!("http://{addr}/hook"))
        .header("X-SweepRoute-Signature", signature)
        .body(body.to_vec())
        .send()
        .await
        .unwrap();
    assert_eq!(response.status().as_u16(), 200);
    let response = reqwest::Client::new()
        .post(format!("http://{addr}/hook"))
        .header(
            "X-SweepRoute-Signature",
            sign_delivery_signature(b"whsec_http_test", timestamp, body),
        )
        .body(br#"{"event":"payment.complete","paymentId":"p2"}"#.to_vec())
        .send()
        .await
        .unwrap();
    assert_eq!(response.status().as_u16(), 401);
    receiver.await.unwrap();
    assert!(
        include_str!("../webhooks.rs").contains(
            "let sig = sign_delivery_signature(plain_secret.expose_secret().as_bytes(), ts, &body);"
        ),
        "webhook dispatch must use the tested core HMAC signer"
    );
}

#[test]
fn test_webhook_envelope_event_id_is_stable() {
    let id = uuid::Uuid::new_v4();
    let payload = serde_json::json!({
        "event": "sweep.confirmed",
        "id": "payload-controlled-id",
        "eventId": "payload-controlled-event-id",
        "batchId": "b1"
    });
    let first = build_delivery_body(id, "sweep.confirmed", &payload);
    let retry = build_delivery_body(id, "sweep.confirmed", &payload);
    assert_eq!(
        first, retry,
        "retry of one logical event must send identical body/event id"
    );
    let parsed: serde_json::Value = serde_json::from_slice(&first).unwrap();
    assert_eq!(parsed["id"], id.to_string());
    assert_eq!(parsed["eventId"], id.to_string());
    assert_eq!(parsed["event"], "sweep.confirmed");
    assert_eq!(parsed["batchId"], "b1");
}

#[test]
fn test_webhook_outcome_dead_letters_after_max_attempts() {
    assert_eq!(
        classify_delivery_outcome(0, Some(500), false),
        DeliveryOutcome::Retry
    );
    assert_eq!(
        classify_delivery_outcome(1, Some(200), false),
        DeliveryOutcome::Delivered
    );
    assert_eq!(
        classify_delivery_outcome(0, None, false),
        DeliveryOutcome::Retry
    );
    assert_eq!(
        classify_delivery_outcome(MAX_WEBHOOK_ATTEMPTS - 1, Some(500), false),
        DeliveryOutcome::DeadLetter
    );
    assert_eq!(
        classify_delivery_outcome(0, Some(400), true),
        DeliveryOutcome::DeadLetter
    );
    assert_eq!(
        [1, 2, 3, 4, 5].map(next_retry_delay_secs),
        [30, 120, 600, 3600, 21600]
    );
}

#[test]
fn test_webhook_envelope_event_matches_header_event_type() {
    // SR-PAY-05: payload must not override the delivery event type;
    // header X-SweepRoute-Event and signed body event must agree.
    let id = uuid::Uuid::new_v4();
    let payload = serde_json::json!({"event": "payment.expired", "paymentId": "p1"});
    let body = build_delivery_body(id, "payment.complete", &payload);
    let parsed: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(parsed["event"], "payment.complete");
    assert_eq!(parsed["eventId"], id.to_string());
}
