use super::*;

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
