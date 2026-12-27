use super::*;
use sweeproute_core::signedconfig::{FeePolicy, RevocationMode, SignedConfig};

// Pre-signed fixture configs. The node holds no signing key, in
// production or in tests (the zero-signing-keys gate scans all of
// src/), so these signatures were produced once, outside the node,
// for exactly the configs built below, against this fixed test
// public key. If core canonical bytes change, these fixtures fail
// and must be regenerated outside the node; that is intended.
const KEY_ID: &str = "platform-test";
const OPERATOR_ID: &str = "op-A";
const PUBLIC_KEY_HEX: &str = "ea4a6c63e29c520abef5507b132ec5f9954776aebebe7b92421eea691446d22c";
const SIG_BASE_EPOCH1: &str = "83e2991e40b3a03dc2b318f1a0ddd639d2607f7bf0735f40119b7c8c25db32ecdaecbf3f7529e6f8629f1773d3093181c770b36d8af672f0013ca30a9f981204";
const SIG_BASE_EPOCH5: &str = "8a1bb2d97b9218a257f1dd1e2c4cc276b9bf819e8eaaa21aa59848d12e6a19ee6d4778fd811f31e7b6b98fc950deef38912c2fe59d1ab11eeee18e933cb6540a";
const SIG_BASE_EPOCH6: &str = "f857b7c02de9591323c0baedaf70ec246c35f6960afad7eb1c8ace20b6c2374daf9d91e4b80df5dbfcdea46ca2da7a60bda9478dafca863d0931ea2261ea4606";
const SIG_BASE_EPOCH7: &str = "b8d4998d0956b95ea9163595a6e619389e6db57c44b38b6dbfab2da94b00ec1840d1aae572f3c14fa49c6a176937bfc52550a7534abfb96da0f08c88ad049305";
const SIG_BASE_EPOCH8: &str = "e0aa4dea5823a69c2dac1c15fc4fcaaa0c69921e4d8d3a3e9b7300391858263477e7b6b8d87dfab9b6c456de6875f5950c62b53790634551a1c2aff00dbc1c09";
const SIG_IMMEDIATE_EPOCH3: &str = "3c376e791bb23553ff925f97df0d3c1a284c7492a06966889168f8aca42f742a8e3a76b906e2fe2cff0d114c88bd7b814033f193255253c7300241faca9cbe0a";
const SIG_GRACE_EPOCH4: &str = "ac97fc3a12ecbeaf0a6ccb0b3260f1fb72e5a85cfa0bd63a9bb6c71615ece1fbf9a0fdc10780b69a334a4158aa4ed3469d7512b5b6936af132b00cf0d2f22f05";
const SIG_IMMEDIATE_EPOCH5: &str = "24ca863c58c4aa9b363d187a763c940430679dd7e802efcae15cf8369da189a52024af2144f9ebc08da35d6f945e9f6d214e238e51e391dbe96accc2e087ae08";
const SIG_WRONG_OPERATOR_EPOCH2: &str = "70776266d2d3801eca0e494a3ecb07fc499092d20637209d5d148ca21c671ce7db92ccec02c24d2ea6cac30beff1bdf748087a1f612d6c8073e4648e25e54108";
const SIG_UNKNOWN_KEY_EPOCH2: &str = "a88410ffba84d8207c2d7a87dd5478e7350433f98c09742c05a58a11bec368b2b6ec10dd492466cdbcde5cb85f44ba52d53834ce3abc8316a4f721507c24050b";

fn public_key() -> [u8; 32] {
    hex::decode(PUBLIC_KEY_HEX)
        .expect("fixture public key hex")
        .try_into()
        .expect("fixture public key length")
}

fn wire_for(cfg: &SignedConfig, signature_hex: &str) -> WireConfig {
    let sig = hex::decode(signature_hex).expect("fixture signature hex");
    WireConfig::from_signed(cfg, &sig)
}

fn base_config(epoch: u64) -> SignedConfig {
    SignedConfig {
        key_id: KEY_ID.to_string(),
        operator_id: OPERATOR_ID.to_string(),
        epoch,
        issued_at: 1_000,
        expires_at: 10_000,
        grace_secs: 1_000,
        revoked_at: 0,
        revocation_mode: RevocationMode::Grace,
        revocation_grace_days: 0,
        revocation_reason_code: 0,
        revocation_effective_at: 0,
        revocation_requested_by: String::new(),
        revocation_second_approver: String::new(),
        fee_policy: FeePolicy::platform_default(),
        flags: 0,
    }
}

fn temp_cache_path(tag: &str) -> PathBuf {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir =
        std::env::temp_dir().join(format!("sweeproute-c29-{}-{tag}-{seq}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp cache dir");
    dir.join("signed-config.json")
}

fn test_gate(path: PathBuf) -> SignedConfigGate {
    SignedConfigGate::enabled(
        OPERATOR_ID.to_string(),
        KEY_ID.to_string(),
        public_key(),
        path,
    )
}

#[test]
fn c29_tamper_rejected_previous_cache_intact() {
    let path = temp_cache_path("tamper");
    let gate = test_gate(path.clone());
    let original = wire_for(&base_config(7), SIG_BASE_EPOCH7);
    gate.apply_wire(&original, 1_000).expect("valid config");
    let persisted_before = std::fs::read(&path).expect("persisted cache");

    let mut tampered = wire_for(&base_config(8), SIG_BASE_EPOCH8);
    tampered.expires_at += 1;
    let err = gate.apply_wire(&tampered, 1_100).unwrap_err();
    assert!(err.contains("bad_signature"), "{err}");
    assert_eq!(gate.epoch(), Some(7));
    assert_eq!(gate.state_name(1_100), "active");
    assert!(gate.may_create_invoice(1_100).is_ok());
    assert_eq!(
        std::fs::read(&path).expect("cache still present"),
        persisted_before
    );
}

#[test]
fn c29_unsigned_rejected() {
    let gate = test_gate(temp_cache_path("unsigned"));
    let unsigned = wire_for(&base_config(1), SIG_BASE_EPOCH1);
    let mut unsigned = unsigned;
    unsigned.signature_hex.clear();
    let err = gate.apply_wire(&unsigned, 1_000).unwrap_err();
    assert!(err.contains("unsigned"), "{err}");
    assert_eq!(gate.epoch(), None);
    assert_eq!(gate.state_name(1_000), "no_licence");
}

#[test]
fn c29_old_epoch_rollback_rejected() {
    let gate = test_gate(temp_cache_path("rollback"));
    gate.apply_wire(&wire_for(&base_config(8), SIG_BASE_EPOCH8), 1_000)
        .expect("epoch 8 applies");
    let err = gate
        .apply_wire(&wire_for(&base_config(7), SIG_BASE_EPOCH7), 1_100)
        .unwrap_err();
    assert!(err.contains("epoch_rollback"), "{err}");
    let err = gate
        .apply_wire(&wire_for(&base_config(8), SIG_BASE_EPOCH8), 1_200)
        .unwrap_err();
    assert!(err.contains("epoch_rollback"), "{err}");
    assert_eq!(gate.epoch(), Some(8));
    assert_eq!(gate.state_name(1_200), "active");
}

#[test]
fn c29_immediate_revocation_pauses_new_invoices() {
    let gate = test_gate(temp_cache_path("immediate"));
    let mut cfg = base_config(3);
    cfg.revoked_at = 5_000;
    cfg.revocation_mode = RevocationMode::Immediate;
    cfg.revocation_reason_code = 42;
    cfg.revocation_effective_at = 5_000;
    cfg.revocation_requested_by = "admin-1".to_string();
    cfg.revocation_second_approver = "admin-2".to_string();
    gate.apply_wire(&wire_for(&cfg, SIG_IMMEDIATE_EPOCH3), 1_000)
        .expect("valid revocation");
    assert_eq!(gate.state_name(1_000), "revoked");
    let err = gate.may_create_invoice(1_000).unwrap_err();
    assert_eq!(err, "revoked");
    assert!(gate.may_settle_existing(1_000));
    assert!(gate.may_settle_existing(50_000));
}

#[test]
fn c29_grace_revocation_allows_until_effective() {
    let gate = test_gate(temp_cache_path("grace"));
    let mut cfg = base_config(4);
    cfg.revoked_at = 5_000;
    cfg.revocation_mode = RevocationMode::Grace;
    cfg.revocation_grace_days = 2;
    cfg.revocation_effective_at = 5_000 + 2 * 86_400;
    cfg.revocation_reason_code = 7;
    cfg.revocation_requested_by = "admin-1".to_string();
    let effective = cfg.revocation_effective_at;
    gate.apply_wire(&wire_for(&cfg, SIG_GRACE_EPOCH4), 1_000)
        .expect("valid grace revocation");
    assert_eq!(gate.state_name(effective - 1), "revocation_grace");
    assert!(gate.may_create_invoice(effective - 1).is_ok());
    assert!(gate.may_settle_existing(effective - 1));
    assert_eq!(gate.state_name(effective), "revoked");
    assert_eq!(gate.may_create_invoice(effective).unwrap_err(), "revoked");
    assert_eq!(
        gate.may_create_invoice(effective + 100).unwrap_err(),
        "revoked"
    );
    assert!(gate.may_settle_existing(effective + 100));
}

#[tokio::test]
async fn c29_outage_keeps_cached_policy_and_settle_always_true() {
    let gate = test_gate_with_operator_key(
        temp_cache_path("outage"),
        temp_cache_path("outage-secret")
            .parent()
            .unwrap()
            .join("secrets"),
    );
    gate.apply_wire(&wire_for(&base_config(5), SIG_BASE_EPOCH5), 1_000)
        .expect("active config");
    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(1))
        .build()
        .expect("test http client");
    let err = gate
        .sync_once(&["http://127.0.0.1:9".to_string()], &http, 2_000)
        .await
        .unwrap_err();
    assert!(err.contains("unreachable"), "{err}");
    assert_eq!(gate.epoch(), Some(5));
    assert_eq!(gate.state_name(2_000), "active");
    assert!(gate.may_create_invoice(2_000).is_ok());
    assert!(gate.may_settle_existing(2_000));
    assert_eq!(gate.state_name(11_000), "grace");
    assert!(gate.may_create_invoice(11_000).is_ok());
    assert!(gate.may_settle_existing(11_000));
    assert_eq!(gate.state_name(11_001), "expired");
    assert_eq!(gate.may_create_invoice(11_001).unwrap_err(), "expired");
    assert!(gate.may_settle_existing(11_001));
}

#[test]
fn c29_cache_persists_and_reloads() {
    let path = temp_cache_path("persist");
    let gate = test_gate(path.clone());
    let mut cfg = base_config(5);
    cfg.revoked_at = 5_000;
    cfg.revocation_mode = RevocationMode::Immediate;
    cfg.revocation_reason_code = 9;
    cfg.revocation_effective_at = 5_000;
    cfg.revocation_requested_by = "admin-1".to_string();
    cfg.revocation_second_approver = "admin-2".to_string();
    gate.apply_wire(&wire_for(&cfg, SIG_IMMEDIATE_EPOCH5), 1_000)
        .expect("revoked config persists");
    assert!(path.exists());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&path)
            .expect("cache metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
    }
    let reloaded = test_gate(path);
    assert_eq!(reloaded.epoch(), Some(5));
    assert_eq!(reloaded.state_name(1_001), "revoked");
    assert_eq!(reloaded.may_create_invoice(1_001).unwrap_err(), "revoked");
    assert!(reloaded.may_settle_existing(1_001));
}

#[test]
fn c29_tampered_cache_file_ignored() {
    let path = temp_cache_path("cache-tamper");
    let gate = test_gate(path.clone());
    gate.apply_wire(&wire_for(&base_config(6), SIG_BASE_EPOCH6), 1_000)
        .expect("valid config persists");
    let mut value: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).expect("read cache")).expect("cache json");
    let expires = value["config"]["expiresAt"].as_u64().expect("expiresAt");
    value["config"]["expiresAt"] = serde_json::json!(expires + 1);
    std::fs::write(&path, serde_json::to_vec(&value).expect("tampered json"))
        .expect("write tampered cache");

    let reloaded = test_gate(path);
    assert_eq!(reloaded.epoch(), None);
    assert_eq!(reloaded.state_name(1_000), "no_licence");
    assert_eq!(
        reloaded.may_create_invoice(1_000).unwrap_err(),
        "no_licence"
    );
    assert!(reloaded.may_settle_existing(1_000));
}

#[test]
fn c29_disabled_allows_and_no_config_pauses() {
    let disabled = SignedConfigGate::disabled();
    assert!(!disabled.is_enabled());
    assert_eq!(disabled.epoch(), None);
    assert_eq!(disabled.state_name(1_000), "disabled");
    assert!(disabled.may_create_invoice(1_000).is_ok());
    assert!(disabled.may_settle_existing(1_000));
    assert_eq!(
        disabled
            .apply_wire(&wire_for(&base_config(1), SIG_BASE_EPOCH1), 1_000)
            .unwrap_err(),
        "signed config gate is disabled"
    );

    let enabled = test_gate(temp_cache_path("no-config"));
    assert!(enabled.is_enabled());
    assert_eq!(enabled.epoch(), None);
    assert_eq!(enabled.state_name(1_000), "no_licence");
    assert_eq!(enabled.may_create_invoice(1_000).unwrap_err(), "no_licence");
    assert!(enabled.may_settle_existing(1_000));
}

#[test]
fn c29_wrong_operator_and_unknown_key_rejected() {
    let gate = test_gate(temp_cache_path("identity"));
    let mut wrong_operator = base_config(2);
    wrong_operator.operator_id = "op-B".to_string();
    let err = gate
        .apply_wire(&wire_for(&wrong_operator, SIG_WRONG_OPERATOR_EPOCH2), 1_000)
        .unwrap_err();
    assert!(err.contains("wrong_operator"), "{err}");

    let mut unknown_key = base_config(2);
    unknown_key.key_id = "other-key".to_string();
    let err = gate
        .apply_wire(&wire_for(&unknown_key, SIG_UNKNOWN_KEY_EPOCH2), 1_000)
        .unwrap_err();
    assert!(err.contains("unknown_key"), "{err}");
    assert_eq!(gate.epoch(), None);
    assert_eq!(gate.state_name(1_000), "no_licence");
}

#[test]
fn c29_partial_env_config_error() {
    assert!(parse_pin_inputs(None, None, None)
        .expect("all absent is disabled")
        .is_none());
    assert!(parse_pin_inputs(Some("  ".to_string()), None, None)
        .expect("blank is absent")
        .is_none());
    assert!(parse_pin_inputs(Some(OPERATOR_ID.to_string()), None, None).is_err());
    assert!(parse_pin_inputs(
        Some(OPERATOR_ID.to_string()),
        Some(KEY_ID.to_string()),
        None
    )
    .is_err());
    assert!(parse_pin_inputs(
        Some(OPERATOR_ID.to_string()),
        Some(KEY_ID.to_string()),
        Some("not-hex".to_string())
    )
    .is_err());
    assert!(parse_pin_inputs(
        Some(OPERATOR_ID.to_string()),
        Some(KEY_ID.to_string()),
        Some("00".to_string())
    )
    .is_err());
    let pin = parse_pin_inputs(
        Some(OPERATOR_ID.to_string()),
        Some(KEY_ID.to_string()),
        Some(hex::encode(public_key())),
    )
    .expect("valid pin")
    .expect("enabled pin");
    assert_eq!(pin.operator_id, OPERATOR_ID);
    assert_eq!(pin.key_id, KEY_ID);
    assert_eq!(pin.public_key, public_key());
}

#[tokio::test]
async fn c29_outage_after_revocation_keeps_revoked_and_settle_always_true() {
    let gate = test_gate_with_operator_key(
        temp_cache_path("outage-revoked"),
        temp_cache_path("outage-revoked-secret")
            .parent()
            .unwrap()
            .join("secrets"),
    );
    let mut cfg = base_config(3);
    cfg.revoked_at = 5_000;
    cfg.revocation_mode = RevocationMode::Immediate;
    cfg.revocation_reason_code = 42;
    cfg.revocation_effective_at = 5_000;
    cfg.revocation_requested_by = "admin-1".to_string();
    cfg.revocation_second_approver = "admin-2".to_string();
    gate.apply_wire(&wire_for(&cfg, SIG_IMMEDIATE_EPOCH3), 1_000)
        .expect("valid revocation");
    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(1))
        .build()
        .expect("test http client");
    // Cloud outage after revocation: cached revocation stays
    // enforced for new invoices, and old paid deposits still settle.
    let err = gate
        .sync_once(&["http://127.0.0.1:9".to_string()], &http, 2_000)
        .await
        .unwrap_err();
    assert!(err.contains("unreachable"), "{err}");
    assert_eq!(gate.state_name(2_000), "revoked");
    assert_eq!(gate.may_create_invoice(2_000).unwrap_err(), "revoked");
    assert!(gate.may_settle_existing(2_000));
    assert!(gate.may_settle_existing(999_999));
}

#[test]
fn c29_cached_grace_and_expiry_enforced_after_restart() {
    let path = temp_cache_path("restart-grace");
    let gate = test_gate(path.clone());
    gate.apply_wire(&wire_for(&base_config(5), SIG_BASE_EPOCH5), 1_000)
        .expect("active config persists");
    // Restart with no cloud contact: the cached config alone drives
    // active, then grace, then expiry for new invoices only.
    let reloaded = test_gate(path);
    assert_eq!(reloaded.state_name(2_000), "active");
    assert!(reloaded.may_create_invoice(2_000).is_ok());
    assert_eq!(reloaded.state_name(11_000), "grace");
    assert!(reloaded.may_create_invoice(11_000).is_ok());
    assert_eq!(reloaded.state_name(11_001), "expired");
    assert_eq!(reloaded.may_create_invoice(11_001).unwrap_err(), "expired");
    assert!(reloaded.may_settle_existing(11_001));
}

// --- sync alignment with shadow /operator/config (config-read) ---

fn test_gate_with_operator_key(path: PathBuf, secret_dir: PathBuf) -> SignedConfigGate {
    let provider = std::sync::Arc::new(
        crate::secrets::FileSecretProvider::with_master_key(
            &secret_dir,
            &secrecy::SecretString::from("signed-config-test-master-key-32-chars".to_string()),
        )
        .expect("secret provider"),
    );
    provider
        .put(
            "operator-cloud-key",
            &secrecy::SecretString::from("ab".repeat(32)),
        )
        .expect("store operator key in secret manager");
    let auth = OperatorKeyAuth::new(
        "op-key-1".to_string(),
        crate::secrets::SecretRef::parse("secret://file/operator-cloud-key").expect("secret ref"),
        provider,
    );
    SignedConfigGate::enabled_with_operator_key(
        OPERATOR_ID.to_string(),
        KEY_ID.to_string(),
        public_key(),
        path,
        Some(auth),
    )
}

/// One-shot HTTP server: captures request heads, serves queued JSON
/// bodies in order. Returns (base_url, captured_heads).
fn spawn_config_server(
    bodies: Vec<String>,
) -> (
    String,
    std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    std::thread::JoinHandle<()>,
) {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind test server");
    let addr = listener.local_addr().expect("server addr");
    let captured = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let sink = std::sync::Arc::clone(&captured);
    let handle = std::thread::spawn(move || {
        for body in bodies {
            let (mut stream, _) = listener.accept().expect("accept");
            let mut buf = Vec::new();
            let mut chunk = [0u8; 1024];
            loop {
                let n = stream.read(&mut chunk).expect("read request");
                if n == 0 {
                    break;
                }
                buf.extend_from_slice(&chunk[..n]);
                if buf.windows(4).any(|w| w == b"\r\n\r\n") {
                    break;
                }
            }
            sink.lock()
                .expect("capture lock")
                .push(String::from_utf8_lossy(&buf).to_string());
            let response = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            stream.write_all(response.as_bytes()).expect("respond");
        }
    });
    (format!("http://{addr}"), captured, handle)
}

fn envelope(wire: &WireConfig) -> String {
    serde_json::json!({
        "epoch": wire.epoch,
        "config": wire,
        "signatureHex": wire.signature_hex,
    })
    .to_string()
}

#[tokio::test]
async fn c29_sync_uses_operator_config_path_and_config_read_key() {
    let secret_dir = temp_cache_path("sync-secret")
        .parent()
        .unwrap()
        .join("secrets");
    let gate = test_gate_with_operator_key(temp_cache_path("sync-renewal"), secret_dir);
    let (base, captured, server) = spawn_config_server(vec![
        envelope(&wire_for(&base_config(1), SIG_BASE_EPOCH1)),
        envelope(&wire_for(&base_config(5), SIG_BASE_EPOCH5)),
    ]);
    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(2))
        .build()
        .expect("test http client");
    // Renewal arrival: epoch 1 then epoch 5 over the aligned route.
    gate.sync_once(std::slice::from_ref(&base), &http, 1_000)
        .await
        .expect("first sync");
    assert_eq!(gate.epoch(), Some(1));
    gate.sync_once(std::slice::from_ref(&base), &http, 1_100)
        .await
        .expect("renewal sync");
    server.join().expect("server thread");
    assert_eq!(gate.epoch(), Some(5));
    assert_eq!(gate.state_name(1_100), "active");
    assert!(gate.may_create_invoice(1_100).is_ok());
    assert!(gate.may_settle_existing(1_100));

    let heads = captured.lock().expect("captured heads").clone();
    assert_eq!(heads.len(), 2);
    for head in &heads {
        let lower = head.to_ascii_lowercase();
        assert!(head.starts_with("GET /operator/config "), "{head}");
        assert!(lower.contains("x-operator-key-id: op-key-1"), "{head}");
        assert!(
            lower.contains(&format!("authorization: bearer {}", "ab".repeat(32))),
            "bearer operator key missing"
        );
        assert!(!lower.contains("x-operator-id"), "{head}");
    }
    // Outage after renewal: cached policy keeps working, old
    // deposits still settle.
    let err = gate
        .sync_once(&["http://127.0.0.1:9".to_string()], &http, 2_000)
        .await
        .unwrap_err();
    assert!(err.contains("unreachable"), "{err}");
    assert_eq!(gate.epoch(), Some(5));
    assert!(gate.may_create_invoice(2_000).is_ok());
    assert!(gate.may_settle_existing(2_000));
}

#[tokio::test]
async fn c29_sync_revocation_arrival_pauses_new_old_deposits_settle() {
    let secret_dir = temp_cache_path("sync-revoke-secret")
        .parent()
        .unwrap()
        .join("secrets");
    let gate = test_gate_with_operator_key(temp_cache_path("sync-revoke"), secret_dir);
    let mut revoked = base_config(3);
    revoked.revoked_at = 5_000;
    revoked.revocation_mode = RevocationMode::Immediate;
    revoked.revocation_reason_code = 42;
    revoked.revocation_effective_at = 5_000;
    revoked.revocation_requested_by = "admin-1".to_string();
    revoked.revocation_second_approver = "admin-2".to_string();
    let (base, _captured, server) = spawn_config_server(vec![
        envelope(&wire_for(&base_config(1), SIG_BASE_EPOCH1)),
        envelope(&wire_for(&revoked, SIG_IMMEDIATE_EPOCH3)),
    ]);
    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(2))
        .build()
        .expect("test http client");
    gate.sync_once(std::slice::from_ref(&base), &http, 1_000)
        .await
        .expect("first sync");
    assert!(gate.may_create_invoice(1_000).is_ok());
    gate.sync_once(std::slice::from_ref(&base), &http, 1_100)
        .await
        .expect("revocation sync");
    server.join().expect("server thread");
    assert_eq!(gate.epoch(), Some(3));
    assert_eq!(gate.state_name(1_100), "revoked");
    assert_eq!(gate.may_create_invoice(1_100).unwrap_err(), "revoked");
    assert!(gate.may_settle_existing(1_100));
    assert!(gate.may_settle_existing(999_999));
}

#[test]
fn c29_operator_key_must_be_secret_manager_reference() {
    // Plaintext in env is refused; only secret://file/<name> passes.
    let err =
        parse_operator_key_inputs(Some("op-key-1".to_string()), Some("ab".repeat(32))).unwrap_err();
    assert!(!err.contains(&"ab".repeat(32)), "error must not echo value");
    assert!(parse_operator_key_inputs(Some("op-key-1".to_string()), None).is_err());
    assert!(
        parse_operator_key_inputs(None, Some("secret://file/operator-cloud-key".to_string()))
            .is_err()
    );
    assert!(parse_operator_key_inputs(None, None)
        .expect("both absent")
        .is_none());
    let (key_id, reference) = parse_operator_key_inputs(
        Some("op-key-1".to_string()),
        Some("secret://file/operator-cloud-key".to_string()),
    )
    .expect("valid inputs")
    .expect("present");
    assert_eq!(key_id, "op-key-1");
    assert_eq!(reference.as_str(), "secret://file/operator-cloud-key");
}

#[tokio::test]
async fn c29_sync_refuses_plain_http_public_endpoint() {
    let secret_dir = temp_cache_path("sync-http-secret")
        .parent()
        .unwrap()
        .join("secrets");
    let gate = test_gate_with_operator_key(temp_cache_path("sync-http"), secret_dir);
    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(1))
        .build()
        .expect("test http client");
    let err = gate
        .sync_once(&["http://cloud.example.test".to_string()], &http, 1_000)
        .await
        .unwrap_err();
    assert!(err.contains("non-HTTPS"), "{err}");
    assert_eq!(gate.epoch(), None);
}

#[test]
fn c29_sync_envelope_mismatch_rejected() {
    let wire = wire_for(&base_config(1), SIG_BASE_EPOCH1);
    let mut value: serde_json::Value =
        serde_json::from_str(&envelope(&wire)).expect("envelope json");
    value["epoch"] = serde_json::json!(99);
    let err = parse_sync_body(value.to_string().as_bytes()).unwrap_err();
    assert!(err.contains("mismatch"), "{err}");
    // Bare wire config without the shadow envelope is refused.
    assert!(parse_sync_body(serde_json::to_string(&wire).unwrap().as_bytes()).is_err());
}

#[test]
fn c29_sync_endpoint_and_key_id_hardening() {
    assert!(validate_sync_endpoint("https://cloud.example.test").is_ok());
    assert!(validate_sync_endpoint("HTTPS://cloud.example.test/base").is_ok());
    assert!(validate_sync_endpoint("http://127.0.0.1:8787").is_ok());
    assert!(validate_sync_endpoint("http://localhost.evil.test").is_err());
    assert!(validate_sync_endpoint("http://127.0.0.1.evil.test").is_err());
    assert!(validate_sync_endpoint("https://trusted.test@evil.test").is_err());
    assert!(validate_sync_endpoint("https://cloud.example.test?x=1").is_err());
    assert!(validate_sync_endpoint("https://cloud.example.test#frag").is_err());
    assert!(validate_sync_endpoint("https://").is_err());
    assert!(validate_sync_endpoint("cloud.example.test").is_err());
    // Header-unsafe key ids are refused before any sync.
    assert!(parse_operator_key_inputs(
        Some("op key 1".to_string()),
        Some("secret://file/operator-cloud-key".to_string())
    )
    .is_err());
    assert!(parse_operator_key_inputs(
        Some("op-key-1\r\nx-injected: 1".to_string()),
        Some("secret://file/operator-cloud-key".to_string())
    )
    .is_err());
}

// --- shared cloud/node golden vector (exact shadow wire JSON) ---

// Same fixture values the shadow cloud lane signs: grace revocation
// revoked at 2000, two grace days, effective 174800. The signature
// and public key were produced outside the node (zero-signing-keys
// gate); the canonical hex is the shared golden vector both sides
// assert, so a core canonical change breaks cloud and node alike.
const GOLDEN_PUBLIC_KEY_HEX: &str =
    "ed4928c628d1c2c6eae90338905995612959273a5c63f93636c14614ac8737d1";
const GOLDEN_SIGNATURE_HEX: &str = "56f81ddd69f05aca1ee99bbf59d94e01edd40d0b85e6d8afb80c7a43225414a08c294d82565fce4a4366ffb8a9f3bb1b43f76ddb4ebd58f02e6145fb615b7f0f";
const GOLDEN_CANONICAL_HEX: &str = "7377656570726f7574653a7369676e65642d636f6e6669673a76310000000a706c6174666f726d2d31000000046f702d610000000761646d696e2d6100000000000000000000000700000000000003e800000000000023280000000000278d0000000000000007d0000000000002aad002000000020007000f42400064000000000000000000000005dc000000000000007f";

fn golden_wire_json(signature_hex: &str) -> String {
    format!(
        r#"{{"keyId":"platform-1","operatorId":"op-a","epoch":7,"issuedAt":1000,"expiresAt":9000,"graceSecs":2592000,"revokedAt":2000,"revocationMode":"grace","revocationGraceDays":2,"revocationReasonCode":7,"revocationEffectiveAt":174800,"revocationRequestedBy":"admin-a","revocationSecondApprover":"","feePolicy":{{"defaultTerms":{{"flatMicros":1000000,"platformBps":100}},"tiers":[],"operatorOverride":null,"merchantOverrides":[],"operatorMarkupBps":0,"operatorBpsCap":1500}},"flags":127,"signatureHex":"{signature_hex}"}}"#
    )
}

#[test]
fn golden_cloud_wire_grace_revocation_accepted() {
    // Exact envelope the shadow cloud publishes on /operator/config.
    let body = format!(
        r#"{{"epoch":7,"config":{},"signatureHex":"{}"}}"#,
        golden_wire_json(GOLDEN_SIGNATURE_HEX),
        GOLDEN_SIGNATURE_HEX
    );
    let wire = parse_sync_body(body.as_bytes()).expect("golden envelope parses");
    let (cfg, _sig) = wire.decode().expect("golden wire decodes");
    assert_eq!(
        hex::encode(sweeproute_core::signedconfig::canonical_bytes(&cfg)),
        GOLDEN_CANONICAL_HEX,
        "canonical bytes must match the shared cloud golden vector"
    );

    let public_key: [u8; 32] = hex::decode(GOLDEN_PUBLIC_KEY_HEX)
        .expect("golden public key hex")
        .try_into()
        .expect("golden public key length");
    let gate = SignedConfigGate::enabled(
        "op-a".to_string(),
        "platform-1".to_string(),
        public_key,
        temp_cache_path("golden-grace"),
    );
    gate.apply_wire(&wire, 2_000)
        .expect("golden config applies");
    assert_eq!(gate.epoch(), Some(7));
    // Before the signed effective time new invoices still work.
    assert_eq!(gate.state_name(174_799), "revocation_grace");
    assert!(gate.may_create_invoice(174_799).is_ok());
    assert!(gate.may_settle_existing(174_799));
    // At and after it new invoices pause; old deposits still settle.
    assert_eq!(gate.state_name(174_800), "revoked");
    assert_eq!(gate.may_create_invoice(174_800).unwrap_err(), "revoked");
    assert_eq!(gate.may_create_invoice(174_801).unwrap_err(), "revoked");
    assert!(gate.may_settle_existing(174_800));
    assert!(gate.may_settle_existing(999_999));
}

#[test]
fn c29_signed_fee_terms_locked_from_cached_config() {
    let gate = test_gate(temp_cache_path("fee-terms"));
    assert!(gate.locked_fee_terms(Some("m-1"), 0).is_none());
    gate.apply_wire(&wire_for(&base_config(1), SIG_BASE_EPOCH1), 1_000)
        .expect("valid config");
    let locked = gate
        .locked_fee_terms(Some("m-1"), 0)
        .expect("signed fee terms");
    assert_eq!(locked.config_epoch, 1);
    assert_eq!(locked.terms.flat_micros, 1_000_000);
    assert_eq!(locked.terms.platform_bps, 100);
    assert_eq!(locked.terms.operator_markup_bps, 0);
    assert!(SignedConfigGate::disabled()
        .locked_fee_terms(None, 0)
        .is_none());
}

// C30 platform collector change. Pre-signed fixture produced outside
// the node for exactly the golden change document in core CORE-18
// (epoch 3, chain 84532, old 0x1111../0x2222.., new 0x3333../0x4444..,
// issued 1000, effective 605800). Node holds no signing key.
const SIG_COLLECTOR_EPOCH3: &str = "8bbf654e7a4b15319929c680a5c463c70933991800538898cf48404c0ce55e4d3846eadd5cc279bd26cf4b865b0dcf0c28fe6df70fff7ec5cbb726ebe811fa02";

fn collector_wire() -> crate::signed_config::WireCollectorChange {
    crate::signed_config::WireCollectorChange {
        key_id: KEY_ID.to_string(),
        operator_id: OPERATOR_ID.to_string(),
        chain_id: 84532,
        epoch: 3,
        issued_at: 1_000,
        effective_at: 605_800,
        old_factory: "0x1111111111111111111111111111111111111111".to_string(),
        old_collector: "0x2222222222222222222222222222222222222222".to_string(),
        new_factory: "0x3333333333333333333333333333333333333333".to_string(),
        new_collector: "0x4444444444444444444444444444444444444444".to_string(),
        flat_micros: 1_000_000,
        platform_bps: 100,
        requested_by: "admin-1".to_string(),
        second_approver: "admin-2".to_string(),
        signing_key_ref: "secret://platform/collector-change-signing".to_string(),
        signature_hex: SIG_COLLECTOR_EPOCH3.to_string(),
    }
}

fn collector_gate(tag: &str) -> SignedConfigGate {
    let gate = test_gate(temp_cache_path(tag));
    gate.init_collector_targets(&[(84532, [0x11; 20], [0x22; 20])])
        .expect("collector targets");
    gate
}

#[cfg(feature = "config-sync")]
#[test]
fn c30_collector_change_new_invoices_only_and_audit() {
    let gate = collector_gate("c30-new");
    let old_lock = gate.lock_collector(84532, 1_000).expect("old lock");
    assert_eq!(old_lock.target.collector, [0x22; 20]);
    gate.apply_collector_change(&collector_wire(), 1_000)
        .expect("signed change accepted into notice");
    // Notice period: new invoices still lock the old pair.
    assert_eq!(
        gate.lock_collector(84532, 605_799)
            .unwrap()
            .target
            .collector,
        [0x22; 20]
    );
    // Effective: only new invoices lock the new pair; old lock unmoved.
    let new_lock = gate.lock_collector(84532, 605_800).unwrap();
    assert_eq!(new_lock.target.factory, [0x33; 20]);
    assert_eq!(new_lock.target.collector, [0x44; 20]);
    assert_eq!(old_lock.target.collector, [0x22; 20]);
    // Append-only audit file beside the cache: proposed + activated.
    let audit = gate.collector_audit_text().expect("audit text");
    assert_eq!(audit.lines().count(), 2, "{audit}");
    assert!(audit.contains("proposed") && audit.contains("activated"));
    assert!(!audit.contains(SIG_COLLECTOR_EPOCH3));
}

#[cfg(feature = "config-sync")]
#[test]
fn c30_collector_tamper_unsigned_replay_veto_fail_closed() {
    let gate = collector_gate("c30-veto");
    let mut tampered = collector_wire();
    tampered.new_collector = "0x9999999999999999999999999999999999999999".to_string();
    assert!(gate.apply_collector_change(&tampered, 1_000).is_err());
    let mut unsigned = collector_wire();
    unsigned.signature_hex = String::new();
    assert!(gate.apply_collector_change(&unsigned, 1_000).is_err());
    assert_eq!(
        gate.lock_collector(84532, 1_000).unwrap().target.collector,
        [0x22; 20]
    );
    gate.apply_collector_change(&collector_wire(), 1_000)
        .expect("valid change");
    // Replay of the same epoch is rejected.
    assert!(gate
        .apply_collector_change(&collector_wire(), 1_001)
        .is_err());
    // Operator veto during notice blocks it forever.
    gate.veto_collector_change(84532, 3, "operator-admin", 2_000)
        .expect("veto");
    assert_eq!(
        gate.lock_collector(84532, 605_800)
            .unwrap()
            .target
            .collector,
        [0x22; 20]
    );
    assert!(gate
        .apply_collector_change(&collector_wire(), 2_001)
        .is_err());
}

#[cfg(not(feature = "config-sync"))]
#[test]
fn c30_collector_change_new_invoices_only_and_audit() {
    // Feature off: no collector surface, changes refused fail-closed.
    let gate = collector_gate("c30-off");
    assert!(gate.lock_collector(84532, 1_000).is_none());
    assert!(gate
        .apply_collector_change(&collector_wire(), 1_000)
        .is_err());
}

#[cfg(feature = "config-sync")]
#[test]
fn c30_collector_wire_matches_core_golden_vector() {
    // Same golden vector as core CORE-18: node wire conversion must
    // produce byte-identical canonical bytes, never a local variant.
    let (change, _sig) = collector_wire().decode().expect("wire decode");
    let bytes = sweeproute_core::signedconfig::collector::collector_canonical_bytes(&change);
    assert_eq!(hex::encode(bytes), "7377656570726f7574653a706c6174666f726d2d636f6c6c6563746f722d6368616e67653a76310000000d706c6174666f726d2d74657374000000046f702d410000000761646d696e2d310000000761646d696e2d320000002a7365637265743a2f2f706c6174666f726d2f636f6c6c6563746f722d6368616e67652d7369676e696e670000000000014a34000000000000000300000000000003e80000000000093e681111111111111111111111111111111111111111222222222222222222222222222222222222222233333333333333333333333333333333333333334444444444444444444444444444444444444444000f42400064");
}

#[cfg(feature = "config-sync")]
#[test]
fn c30_new_factory_deposit_blocked_until_sweeper_claims_it() {
    // Sweeper and manual trigger queue batches only for the pinned
    // factory, and the claim SQL filters on it. A deposit locked to
    // a new factory would never be claimed, so invoice creation must
    // refuse it fail-closed instead of stranding paid funds.
    let gate = collector_gate("c30-claimable");
    let pinned = [0x11; 20];
    let old_lock = gate.lock_collector(84532, 1_000).expect("old lock");
    assert!(crate::signed_config::ensure_sweep_claimable(Some(old_lock), &pinned).is_ok());
    assert!(crate::signed_config::ensure_sweep_claimable(None, &pinned).is_ok());
    gate.apply_collector_change(&collector_wire(), 1_000)
        .expect("signed change accepted into notice");
    let new_lock = gate.lock_collector(84532, 605_800).unwrap();
    assert_eq!(new_lock.target.factory, [0x33; 20]);
    let err = crate::signed_config::ensure_sweep_claimable(Some(new_lock), &pinned)
        .expect_err("new factory must be blocked");
    assert!(err.contains("not sweep-claimable"), "{err}");
}
