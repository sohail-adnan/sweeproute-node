//! Tests use precomputed Ed25519 test vectors (public key
//! below, signatures made once for the fixed version/payload
//! pairs in `vector`). The node only ever verifies: no signing
//! key material exists in this crate, which also keeps the
//! static zero-signing-keys gate green.

use super::*;

/// Test verifying key (hex) for the vectors below.
const TEST_PUBKEY_HEX: &str = "ea4a6c63e29c520abef5507b132ec5f9954776aebebe7b92421eea691446d22c";

fn vector(version: &str, payload: &[u8]) -> RemotePatchManifest {
    let (checksum, signature) = match (version, payload) {
        ("1.0.0", b"payload-v1") => (
            "7b3d0a12fb49b07319fc69f17d940ac70c3e8741f39d6a311359ce8205375d31",
            "62be119cae754c2919472f32118d031350b0291f7674f5620a5525945c14c18d9ea9006c7abb1d361bece4cdc3e6506fdfbd03fce67630d73df18e6c5405be03",
        ),
        ("2.0.0", b"payload-v2") => (
            "0cbfa847619d688226855278706687a40d82dd74d8ab8ba7cef414309ebfb1d6",
            "8bb074afc5e93641fc00443dbe60f0580df4839c743750286bc241f8ea05c5b6ca88c359baa1e65a403aa4868fbfc32ccbf66bce323a2f9fe039d7884cb17d05",
        ),
        ("1.0.0", b"v1") => (
            "3bfc269594ef649228e9a74bab00f042efc91d5acc6fbee31a382e80d42388fe",
            "6d575ab0b66000ad790bd8909637713f9ede74bf01b27bf4fca22c2009afa8f47800b1dbb8ab125f544839df857dbc609c3f471209cf0cefc72a444632751b02",
        ),
        ("2.0.0", b"v2") => (
            "fb04dcb6970e4c3d1873de51fd5a50d7bb46b3383113602665c350ec40b5f990",
            "cdc0bdcfca8a68634e976d5b15463d243a9e55b9c21ec745de79f3f7bcfdd623d938aa7229262ba74e9b1ce3961c90ce4b5a9ff33d31e061116e8f40bec2f502",
        ),
        ("2.0.0", b"v2b") => (
            "dcad49e6b5fca5912c0d1ad19c088e931e294d69286246777253f479a5bf35d4",
            "439ba428065719e9d1ea46527d5519b56092a25e6ce26b56f06a43866ecf379c84a0bf772331ca5c70b55da52a4d9061bbe4769fb5d46f4bdb53590e73381a0e",
        ),
        ("1.0.0", b"good") => (
            "770e607624d689265ca6c44884d0807d9b054d23c473c106c72be9de08b7376c",
            "c1135618009da189e93548a4f1283bb99c07a53d125197a9e9ac82480ba7c5bd073af17fbbfb82d0069d054e06fd505628e225975bec7ba58ed095bfd51f6d0a",
        ),
        _ => panic!("no test vector for {version}"),
    };
    RemotePatchManifest {
        version: version.to_string(),
        checksum: checksum.to_string(),
        signature: signature.to_string(),
        payload: payload.to_vec(),
        defect_fingerprint: Some("defect-1".into()),
        kill_switch: None,
    }
}

fn book() -> PatchBook {
    PatchBook::from_public_key_hex(TEST_PUBKEY_HEX)
}

fn offered(b: &mut PatchBook, version: &str, payload: &[u8]) -> Uuid {
    let id = Uuid::new_v4();
    b.offer(vector(version, payload), id).expect("offer");
    b.approve(id, Uuid::new_v4()).expect("approve");
    id
}

#[test]
fn valid_signature_and_checksum_offer_and_apply() {
    let mut b = book();
    let id = offered(&mut b, "1.0.0", b"payload-v1");
    b.apply(id, true).expect("apply");
    assert_eq!(
        b.get(id).map(PatchRecord::status),
        Some(PatchStatus::Applied)
    );
    assert_eq!(b.current_version(), Some("1.0.0"));
    assert_eq!(b.current_payload(), Some(b"payload-v1".as_slice()));
}

#[test]
fn tampered_payload_refused_by_checksum() {
    let mut b = book();
    let mut m = vector("1.0.0", b"good");
    m.payload = b"evil".to_vec();
    assert_eq!(b.offer(m, Uuid::new_v4()), Err(PatchError::BadChecksum));
    assert_eq!(b.current_version(), None);
    assert!(b.list().is_empty());
}

#[test]
fn tampered_signature_refused() {
    let mut b = book();
    let mut m = vector("1.0.0", b"good");
    let mut bytes = hex::decode(&m.signature).expect("hex");
    bytes[0] ^= 0x01;
    m.signature = hex::encode(bytes);
    assert_eq!(b.offer(m, Uuid::new_v4()), Err(PatchError::BadSignature));
}

#[test]
fn tampered_version_refused_by_signature() {
    let mut b = book();
    let mut m = vector("1.0.0", b"good");
    m.version = "9.9.9".into();
    assert_eq!(b.offer(m, Uuid::new_v4()), Err(PatchError::BadSignature));
}

#[test]
fn downgrade_and_equal_version_refused() {
    let mut b = book();
    let id = offered(&mut b, "2.0.0", b"v2");
    b.apply(id, true).expect("apply");
    assert!(matches!(
        b.offer(vector("1.0.0", b"v1"), Uuid::new_v4()),
        Err(PatchError::Downgrade { .. })
    ));
    assert!(matches!(
        b.offer(vector("2.0.0", b"v2b"), Uuid::new_v4()),
        Err(PatchError::Downgrade { .. })
    ));
    assert_eq!(b.current_version(), Some("2.0.0"));
}

#[test]
fn kill_switch_blocks_apply_and_changes_nothing() {
    let mut b = book();
    let id = offered(&mut b, "1.0.0", b"v1");
    b.engage_kill_switch();
    assert_eq!(b.apply(id, true), Err(PatchError::KillSwitchEngaged));
    assert_eq!(
        b.get(id).map(PatchRecord::status),
        Some(PatchStatus::Approved)
    );
    assert_eq!(b.current_version(), None);
    b.release_kill_switch();
    b.apply(id, true).expect("apply after release");
    assert_eq!(b.current_version(), Some("1.0.0"));
}

#[test]
fn health_gate_uses_real_health_and_blocks_when_db_down() {
    let mut b = book();
    let id = offered(&mut b, "1.0.0", b"v1");
    assert_eq!(b.apply(id, false), Err(PatchError::HealthGateFailed));
    assert_eq!(
        b.get(id).map(PatchRecord::status),
        Some(PatchStatus::Approved)
    );
    assert_eq!(b.current_version(), None);
}

#[test]
fn rollback_restores_previous_version_and_payload() {
    let mut b = book();
    let first = offered(&mut b, "1.0.0", b"payload-v1");
    b.apply(first, true).expect("apply v1");
    let second = offered(&mut b, "2.0.0", b"payload-v2");
    b.apply(second, true).expect("apply v2");
    assert_eq!(b.current_version(), Some("2.0.0"));
    b.rollback(second).expect("rollback");
    assert_eq!(b.current_version(), Some("1.0.0"));
    assert_eq!(b.current_payload(), Some(b"payload-v1".as_slice()));
    assert_eq!(
        b.get(second).map(PatchRecord::status),
        Some(PatchStatus::RolledBack)
    );
}

#[test]
fn applied_kill_switch_config_disables_module() {
    let mut b = book();
    let mut m = vector("1.0.0", b"v1");
    m.kill_switch = Some(KillSwitchConfig {
        disable_modules: vec!["sweeper".into()],
        disable_routes: vec![],
        disable_workers: vec![],
    });
    let id = Uuid::new_v4();
    b.offer(m, id).expect("offer");
    b.approve(id, Uuid::new_v4()).expect("approve");
    b.apply(id, true).expect("apply");
    assert!(b.is_module_disabled("sweeper"));
    assert!(!b.is_module_disabled("watcher"));
}

#[test]
fn unapproved_patch_cannot_be_applied() {
    let mut b = book();
    let id = Uuid::new_v4();
    b.offer(vector("1.0.0", b"v1"), id).expect("offer");
    assert!(matches!(
        b.apply(id, true),
        Err(PatchError::InvalidTransition { .. })
    ));
    assert_eq!(b.current_version(), None);
}

#[test]
fn no_verifying_key_refuses_every_offer() {
    let mut b = PatchBook::new(None);
    assert_eq!(
        b.offer(vector("1.0.0", b"v1"), Uuid::new_v4()),
        Err(PatchError::NoVerifyingKey)
    );
}
