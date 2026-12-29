use super::*;
use ed25519_dalek::{Signer, SigningKey};

fn keypair() -> SigningKey {
    SigningKey::from_bytes(&[7u8; 32])
}

fn signed_manifest(signing: &SigningKey, version: &str, payload: &[u8]) -> RemotePatchManifest {
    let checksum = checksum_hex(payload);
    let signature = signing.sign(&signing_bytes(version, &checksum, payload));
    RemotePatchManifest {
        version: version.to_string(),
        checksum,
        signature: hex::encode(signature.to_bytes()),
        payload: payload.to_vec(),
        defect_fingerprint: Some("defect-1".into()),
        kill_switch: None,
    }
}

fn book(signing: &SigningKey) -> PatchBook {
    PatchBook::new(Some(signing.verifying_key()))
}

fn offered(book: &mut PatchBook, signing: &SigningKey, version: &str, payload: &[u8]) -> Uuid {
    let id = Uuid::new_v4();
    book.offer(signed_manifest(signing, version, payload), id)
        .expect("offer");
    book.approve(id, Uuid::new_v4()).expect("approve");
    id
}

#[test]
fn valid_signature_and_checksum_offer_and_apply() {
    let signing = keypair();
    let mut b = book(&signing);
    let id = offered(&mut b, &signing, "1.0.0", b"payload-v1");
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
    let signing = keypair();
    let mut b = book(&signing);
    let mut m = signed_manifest(&signing, "1.0.0", b"good");
    m.payload = b"evil".to_vec();
    assert_eq!(b.offer(m, Uuid::new_v4()), Err(PatchError::BadChecksum));
    assert_eq!(b.current_version(), None);
    assert!(b.list().is_empty());
}

#[test]
fn tampered_signature_refused() {
    let signing = keypair();
    let mut b = book(&signing);
    let mut m = signed_manifest(&signing, "1.0.0", b"good");
    let mut bytes = hex::decode(&m.signature).expect("hex");
    bytes[0] ^= 0xff;
    m.signature = hex::encode(bytes);
    assert_eq!(b.offer(m, Uuid::new_v4()), Err(PatchError::BadSignature));
}

#[test]
fn tampered_version_refused_by_signature() {
    let signing = keypair();
    let mut b = book(&signing);
    let mut m = signed_manifest(&signing, "1.0.0", b"good");
    m.version = "9.9.9".into();
    assert_eq!(b.offer(m, Uuid::new_v4()), Err(PatchError::BadSignature));
}

#[test]
fn downgrade_and_equal_version_refused() {
    let signing = keypair();
    let mut b = book(&signing);
    let id = offered(&mut b, &signing, "2.0.0", b"v2");
    b.apply(id, true).expect("apply");
    assert!(matches!(
        b.offer(signed_manifest(&signing, "1.0.0", b"v1"), Uuid::new_v4()),
        Err(PatchError::Downgrade { .. })
    ));
    assert!(matches!(
        b.offer(signed_manifest(&signing, "2.0.0", b"v2b"), Uuid::new_v4()),
        Err(PatchError::Downgrade { .. })
    ));
    assert_eq!(b.current_version(), Some("2.0.0"));
}

#[test]
fn kill_switch_blocks_apply_and_changes_nothing() {
    let signing = keypair();
    let mut b = book(&signing);
    let id = offered(&mut b, &signing, "1.0.0", b"v1");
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
    let signing = keypair();
    let mut b = book(&signing);
    let id = offered(&mut b, &signing, "1.0.0", b"v1");
    assert_eq!(b.apply(id, false), Err(PatchError::HealthGateFailed));
    assert_eq!(
        b.get(id).map(PatchRecord::status),
        Some(PatchStatus::Approved)
    );
    assert_eq!(b.current_version(), None);
}

#[test]
fn rollback_restores_previous_version_and_payload() {
    let signing = keypair();
    let mut b = book(&signing);
    let first = offered(&mut b, &signing, "1.0.0", b"payload-v1");
    b.apply(first, true).expect("apply v1");
    let second = offered(&mut b, &signing, "2.0.0", b"payload-v2");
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
    let signing = keypair();
    let mut b = book(&signing);
    let mut m = signed_manifest(&signing, "1.0.0", b"v1");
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
    let signing = keypair();
    let mut b = book(&signing);
    let id = Uuid::new_v4();
    b.offer(signed_manifest(&signing, "1.0.0", b"v1"), id)
        .expect("offer");
    assert!(matches!(
        b.apply(id, true),
        Err(PatchError::InvalidTransition { .. })
    ));
    assert_eq!(b.current_version(), None);
}

#[test]
fn no_verifying_key_refuses_every_offer() {
    let signing = keypair();
    let mut b = PatchBook::new(None);
    assert_eq!(
        b.offer(signed_manifest(&signing, "1.0.0", b"v1"), Uuid::new_v4()),
        Err(PatchError::NoVerifyingKey)
    );
}
