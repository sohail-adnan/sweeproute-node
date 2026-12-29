use super::c30::{collector_gate, collector_wire};

// C31 gate-level proof: the C30 second-approval flow (a signed
// change sitting in its notice period) produces a Safe-ready
// proposal packet through the gate, bound to the exact change and
// to the Safe address the operator configured. The fixture change
// is the core golden change (epoch 3, chain 84532); the Safe
// address here is a local test address, never a real Safe.

const TEST_SAFE: &str = "0x5555555555555555555555555555555555555555";

#[cfg(feature = "config-sync")]
#[test]
fn c31_gate_produces_safe_proposal_for_pending_change() {
    let gate = collector_gate("c31-proposal");
    // No pending change yet: the gate answers None, not an error.
    assert_eq!(
        gate.safe_proposal_for_pending(84532, TEST_SAFE, 1_000).ok(),
        Some(None)
    );
    assert!(
        gate.apply_collector_change(&collector_wire(), 1_000)
            .is_ok(),
        "signed change accepted into notice"
    );
    let rendered = gate.safe_proposal_for_pending(84532, TEST_SAFE, 2_000);
    assert!(rendered.is_ok(), "proposal renders: {rendered:?}");
    // A missing bundle degrades to Null, and the field assertions
    // below then fail with the diff instead of passing silently.
    let bundle = rendered
        .ok()
        .and_then(|pending| pending)
        .unwrap_or(serde_json::Value::Null);
    assert_eq!(bundle["chainId"], "84532");
    assert_eq!(bundle["createdAt"], 2_000);
    assert_eq!(
        bundle["transactions"][0]["to"],
        bundle["meta"]["createdFromSafeAddress"]
    );
    // The bundle verifies against the decoded pending change.
    let mut verified = false;
    if let Ok((change, _sig)) = collector_wire().decode() {
        if let Ok(safe) = sweeproute_core::evm::parse_address(TEST_SAFE) {
            verified =
                crate::signed_config::safe_proposal::verify_safe_proposal(&bundle, &change, &safe)
                    .is_ok();
        }
    }
    assert!(verified, "gate bundle verifies against the pending change");
    // A malformed Safe address is refused, never rendered.
    assert!(gate
        .safe_proposal_for_pending(84532, "not-an-address", 3_000)
        .is_err());
    // An unknown chain has no pending change.
    assert_eq!(
        gate.safe_proposal_for_pending(8453, TEST_SAFE, 4_000).ok(),
        Some(None)
    );
}

#[cfg(not(feature = "config-sync"))]
#[test]
fn c31_gate_produces_safe_proposal_for_pending_change() {
    // Feature off: the proposal surface refuses fail-closed.
    let gate = collector_gate("c31-proposal-off");
    assert!(gate
        .safe_proposal_for_pending(84532, TEST_SAFE, 1_000)
        .is_err());
}
