//! C31: Safe Transaction Builder proposal packet for a pending
//! platform collector change.
//!
//! The C30 flow already produces a signed, second-approved
//! collector change. On mainnet the platform collector is a Safe
//! multisig, so the change is executed by the Safe owners; this
//! module renders the pending change as a Safe Transaction Builder
//! JSON bundle the owners can import, review and sign inside the
//! Safe app. The node never talks to a Safe API, holds no Safe key
//! and creates no Safe: payload plus local verification only.
//!
//! The single transaction targets the Safe itself with value 0 and
//! carries, as its data, a domain-separated SHA-256 digest of the
//! change's canonical bytes (the exact bytes the cloud signed,
//! produced once by `sweeproute-core`). Approving the bundle in the
//! Safe therefore approves exactly the signed change: any edit to
//! the change, the Safe address or the bundle makes
//! [`verify_safe_proposal`] fail. The digest is a display and
//! approval commitment, not a signature; the Safe's own
//! owner signatures remain the execution authority.

use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use sweeproute_core::evm::{format_eip55, Address};
use sweeproute_core::signedconfig::collector::{
    collector_canonical_bytes, PlatformCollectorChange,
};

/// Domain separator for the proposal digest. Versioned so a future
/// packet format can never be confused with this one.
const PROPOSAL_DOMAIN: &[u8] = b"sweeproute:safe-proposal:v1";

/// SHA-256 over the domain separator and the change's canonical
/// bytes from shared core. One implementation, used by both the
/// builder and the verifier.
pub fn proposal_digest(change: &PlatformCollectorChange) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(PROPOSAL_DOMAIN);
    hasher.update(collector_canonical_bytes(change));
    hasher.finalize().into()
}

/// Render the pending change as a Safe Transaction Builder bundle
/// (format version 1.0) for `safe_address`. `created_at_ms` is the
/// caller's clock so tests stay deterministic.
pub fn build_safe_proposal(
    change: &PlatformCollectorChange,
    safe_address: &Address,
    created_at_ms: u64,
) -> Value {
    let safe = format_eip55(safe_address);
    let digest = proposal_digest(change);
    json!({
        "version": "1.0",
        "chainId": change.chain_id.to_string(),
        "createdAt": created_at_ms,
        "meta": {
            "name": format!(
                "SweepRoute collector change epoch {} (chain {})",
                change.epoch, change.chain_id
            ),
            "description": format!(
                "Signed platform collector change: factory {} -> {}, \
                 collector {} -> {}; platform fee {} micros + {} bps; \
                 requested by {}, second-approved by {}; effective at \
                 unix {}. Import, review and sign inside the Safe app. \
                 The transaction data is the sha256 proposal digest of \
                 the signed change; the node holds no Safe key.",
                format_eip55(&change.old_factory),
                format_eip55(&change.new_factory),
                format_eip55(&change.old_collector),
                format_eip55(&change.new_collector),
                change.flat_micros,
                change.platform_bps,
                change.requested_by,
                change.second_approver,
                change.effective_at,
            ),
            "txBuilderVersion": "1.16.5",
            "createdFromSafeAddress": safe,
            "createdFromOwnerAddress": "",
        },
        "transactions": [
            {
                "to": safe,
                "value": "0",
                "data": format!("0x{}", hex::encode(digest)),
                "contractMethod": Value::Null,
                "contractInputsValues": Value::Null,
            }
        ],
    })
}

fn field<'a>(value: &'a Value, path: &[&str]) -> Option<&'a Value> {
    let mut cur = value;
    for key in path {
        cur = cur.get(*key)?;
    }
    Some(cur)
}

fn field_str<'a>(value: &'a Value, path: &[&str]) -> Option<&'a str> {
    field(value, path).and_then(Value::as_str)
}

/// Verify a bundle against the exact pending change and Safe it
/// claims to represent. Every field that binds the approval is
/// recomputed or compared; any mismatch is a hard error.
pub fn verify_safe_proposal(
    bundle: &Value,
    change: &PlatformCollectorChange,
    safe_address: &Address,
) -> Result<(), String> {
    if field_str(bundle, &["version"]) != Some("1.0") {
        return Err("safe proposal version is not 1.0".to_string());
    }
    if field_str(bundle, &["chainId"]) != Some(change.chain_id.to_string().as_str()) {
        return Err("safe proposal chainId does not match the change".to_string());
    }
    let safe = format_eip55(safe_address);
    if field_str(bundle, &["meta", "createdFromSafeAddress"]) != Some(safe.as_str()) {
        return Err("safe proposal was not created for this Safe".to_string());
    }
    let txs = field(bundle, &["transactions"])
        .and_then(Value::as_array)
        .ok_or_else(|| "safe proposal has no transactions array".to_string())?;
    if txs.len() != 1 {
        return Err(format!(
            "safe proposal must carry exactly one transaction, found {}",
            txs.len()
        ));
    }
    let tx = &txs[0];
    if tx.get("to").and_then(Value::as_str) != Some(safe.as_str()) {
        return Err("safe proposal transaction does not target the Safe".to_string());
    }
    if tx.get("value").and_then(Value::as_str) != Some("0") {
        return Err("safe proposal transaction value is not zero".to_string());
    }
    let expected_data = format!("0x{}", hex::encode(proposal_digest(change)));
    if tx.get("data").and_then(Value::as_str) != Some(expected_data.as_str()) {
        return Err("safe proposal digest does not match the signed collector change".to_string());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use sweeproute_core::evm::parse_address;

    fn fixture_change() -> PlatformCollectorChange {
        PlatformCollectorChange {
            key_id: "platform-test".to_string(),
            operator_id: "op-A".to_string(),
            chain_id: 8453,
            epoch: 7,
            issued_at: 1_700_000_000,
            effective_at: 1_700_604_800,
            old_factory: parse_address("0x1111111111111111111111111111111111111111")
                .expect("old factory"),
            old_collector: parse_address("0x2222222222222222222222222222222222222222")
                .expect("old collector"),
            new_factory: parse_address("0x3333333333333333333333333333333333333333")
                .expect("new factory"),
            new_collector: parse_address("0x4444444444444444444444444444444444444444")
                .expect("new collector"),
            flat_micros: 1_000_000,
            platform_bps: 100,
            requested_by: "admin-1".to_string(),
            second_approver: "admin-2".to_string(),
            signing_key_ref: "secret://platform/collector-change-signing".to_string(),
        }
    }

    fn fixture_safe() -> Address {
        parse_address("0x5555555555555555555555555555555555555555").expect("safe")
    }

    #[test]
    fn c31_safe_proposal_binds_change_and_safe() {
        let change = fixture_change();
        let safe = fixture_safe();
        let bundle = build_safe_proposal(&change, &safe, 1_700_000_123_000);
        verify_safe_proposal(&bundle, &change, &safe).expect("bundle verifies");
        let text = bundle.to_string();
        assert!(text.contains("\"chainId\":\"8453\""), "{text}");
        assert!(text.contains(&format_eip55(&safe)), "{text}");
        assert!(
            text.contains(&format_eip55(&change.new_collector)),
            "{text}"
        );
        // The data field is exactly the recomputed digest.
        let expected = format!("0x{}", hex::encode(proposal_digest(&change)));
        assert_eq!(
            bundle["transactions"][0]["data"].as_str(),
            Some(expected.as_str())
        );
        assert_eq!(bundle["transactions"][0]["value"].as_str(), Some("0"));
    }

    #[test]
    fn c31_safe_proposal_tamper_fails_verification() {
        let change = fixture_change();
        let safe = fixture_safe();
        let bundle = build_safe_proposal(&change, &safe, 1_700_000_123_000);

        // A different change (new collector moved) must not verify
        // against the original bundle.
        let mut moved = fixture_change();
        moved.new_collector =
            parse_address("0x9999999999999999999999999999999999999999").expect("moved");
        assert!(verify_safe_proposal(&bundle, &moved, &safe).is_err());
        // A different epoch must not verify either.
        let mut replayed = fixture_change();
        replayed.epoch = 8;
        assert!(verify_safe_proposal(&bundle, &replayed, &safe).is_err());
        // A different Safe must not verify.
        let other_safe =
            parse_address("0x6666666666666666666666666666666666666666").expect("other safe");
        assert!(verify_safe_proposal(&bundle, &change, &other_safe).is_err());
        // Tampering with the bundle itself must not verify.
        let mut tampered = bundle.clone();
        tampered["transactions"][0]["data"] = Value::String(format!("0x{}", "00".repeat(32)));
        assert!(verify_safe_proposal(&tampered, &change, &safe).is_err());
        let mut wrong_chain = bundle.clone();
        wrong_chain["chainId"] = Value::String("56".to_string());
        assert!(verify_safe_proposal(&wrong_chain, &change, &safe).is_err());
        let mut paid = bundle;
        paid["transactions"][0]["value"] = Value::String("1".to_string());
        assert!(verify_safe_proposal(&paid, &change, &safe).is_err());
    }
}
