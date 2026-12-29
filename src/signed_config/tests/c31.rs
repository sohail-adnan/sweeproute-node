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
    match gate.safe_proposal_for_pending(84532, TEST_SAFE, 1_000) {
        Ok(None) => {}
        other => {
            assert!(false, "expected Ok(None) before any change, got {other:?}");
            return;
        }
    }
    assert!(
        gate.apply_collector_change(&collector_wire(), 1_000)
            .is_ok(),
        "signed change accepted into notice"
    );
    let bundle = match gate.safe_proposal_for_pending(84532, TEST_SAFE, 2_000) {
        Ok(Some(bundle)) => bundle,
        other => {
            assert!(false, "pending change must yield a bundle, got {other:?}");
            return;
        }
    };
    assert_eq!(bundle["chainId"], "84532");
    assert_eq!(bundle["createdAt"], 2_000);
    assert_eq!(
        bundle["transactions"][0]["to"],
        bundle["meta"]["createdFromSafeAddress"]
    );
    // The bundle verifies against the decoded pending change.
    let (change, _sig) = match collector_wire().decode() {
        Ok(pair) => pair,
        Err(e) => {
            assert!(false, "wire decode failed: {e}");
            return;
        }
    };
    let safe = match sweeproute_core::evm::parse_address(TEST_SAFE) {
        Ok(address) => address,
        Err(e) => {
            assert!(false, "safe address parses: {e}");
            return;
        }
    };
    assert!(
        crate::signed_config::safe_proposal::verify_safe_proposal(&bundle, &change, &safe).is_ok(),
        "gate bundle verifies against the pending change"
    );
    // A malformed Safe address is refused, never rendered.
    assert!(gate
        .safe_proposal_for_pending(84532, "not-an-address", 3_000)
        .is_err());
    // An unknown chain has no pending change.
    match gate.safe_proposal_for_pending(8453, TEST_SAFE, 4_000) {
        Ok(None) => {}
        other => {
            assert!(false, "expected Ok(None) for unknown chain, got {other:?}");
        }
    }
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
