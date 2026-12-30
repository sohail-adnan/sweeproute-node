//! C42 authority matrix for the per-region fiat rail
//! switches, proven at the node's pure adapter seam
//! (`decide_region`) with struct-built configs: the node
//! holds no signing keys, so signed fixtures cannot be
//! minted here; core proves the same matrix end-to-end over
//! verified signatures (CORE-16.E10).

use super::*;
use sweeproute_core::signedconfig::{RailRegion, RegionDecision, SwitchSource};

use crate::signed_config::region_gate::decide_region;

fn decided_config() -> SignedConfig {
    let mut cfg = base_config(9);
    cfg.region_switches = RegionSwitches::empty()
        .with(RailRegion::Upi, true)
        .with(RailRegion::Gulf, false);
    cfg
}

#[test]
fn region_decision_authority_matrix() {
    let cfg = decided_config();
    // Cloud off beats local on: the signed value is final.
    assert_eq!(
        decide_region(Some(&cfg), RailRegion::Gulf, Some(true)),
        RegionDecision {
            enabled: false,
            source: SwitchSource::Cloud,
        }
    );
    // Cloud on beats local off, in the other direction too.
    assert_eq!(
        decide_region(Some(&cfg), RailRegion::Upi, Some(false)),
        RegionDecision {
            enabled: true,
            source: SwitchSource::Cloud,
        }
    );
    // A cached config that does not decide a region retires
    // the local fallback entirely: on, by default.
    assert_eq!(
        decide_region(Some(&cfg), RailRegion::Spei, Some(false)),
        RegionDecision {
            enabled: true,
            source: SwitchSource::Default,
        }
    );
    // No config yet: the local fallback applies.
    assert_eq!(
        decide_region(None, RailRegion::Gulf, Some(false)),
        RegionDecision {
            enabled: false,
            source: SwitchSource::Local,
        }
    );
    assert_eq!(
        decide_region(None, RailRegion::Gulf, Some(true)),
        RegionDecision {
            enabled: true,
            source: SwitchSource::Local,
        }
    );
    // Neither authority: on by default, so an upgrade never
    // silently turns a working rail off.
    assert_eq!(
        decide_region(None, RailRegion::Gulf, None),
        RegionDecision {
            enabled: true,
            source: SwitchSource::Default,
        }
    );
}

#[test]
fn disabled_gate_reports_default_on_for_every_region() {
    let gate = SignedConfigGate::disabled();
    for region in RailRegion::ALL {
        assert_eq!(
            gate.region_decision(region),
            RegionDecision {
                enabled: true,
                source: SwitchSource::Default,
            },
            "region {} must default on with no switch set",
            region.wire()
        );
    }
}

const UPI_OFF_EPOCH9_WIRE_JSON: &str = r#"{"keyId":"platform-test","operatorId":"op-A","epoch":9,"issuedAt":1000,"expiresAt":10000,"graceSecs":1000,"revokedAt":0,"revocationMode":"grace","revocationGraceDays":0,"revocationReasonCode":0,"revocationEffectiveAt":0,"revocationRequestedBy":"","revocationSecondApprover":"","feePolicy":{"defaultTerms":{"flatMicros":1000000,"platformBps":100},"tiers":[],"operatorOverride":null,"merchantOverrides":[],"operatorMarkupBps":0,"operatorBpsCap":1500},"flags":0,"regionSwitches":[{"region":"upi","enabled":false}],"signatureHex":"76628f1dbf31b30ad1071e3025d30c18e84aebe329e85dc911f1f654ed6573a5f61f44be80acef3a663f15ab69696057af17bf38d8bc20417e32d2db16c5680c"}"#;
const UPI_ON_EPOCH10_WIRE_JSON: &str = r#"{"keyId":"platform-test","operatorId":"op-A","epoch":10,"issuedAt":1000,"expiresAt":10000,"graceSecs":1000,"revokedAt":0,"revocationMode":"grace","revocationGraceDays":0,"revocationReasonCode":0,"revocationEffectiveAt":0,"revocationRequestedBy":"","revocationSecondApprover":"","feePolicy":{"defaultTerms":{"flatMicros":1000000,"platformBps":100},"tiers":[],"operatorOverride":null,"merchantOverrides":[],"operatorMarkupBps":0,"operatorBpsCap":1500},"flags":0,"regionSwitches":[{"region":"upi","enabled":true}],"signatureHex":"127cfe43d6818348e8e914fac07b86ed96c509400326d842f7a2bee9911f8370837fcbd818dc79f013fc2b0a946157104826a70043074a1a57dbfb041e055a01"}"#;

#[test]
fn cloud_wire_switches_upi_off_and_back_on() {
    let gate = test_gate(temp_cache_path("cloud-region-switch"));
    gate.set_local_fallback(RailRegion::Upi, Some(true));
    gate.set_local_fallback(RailRegion::Spei, Some(false));

    let epoch9: WireConfig =
        serde_json::from_str(UPI_OFF_EPOCH9_WIRE_JSON).expect("epoch 9 wire JSON parses");
    gate.apply_wire(&epoch9, 1_000).expect("epoch 9 applies");
    assert_eq!(
        gate.region_decision(RailRegion::Upi),
        RegionDecision {
            enabled: false,
            source: SwitchSource::Cloud,
        }
    );
    // Undecided regions retire local fallback once a signed config is cached.
    assert_eq!(
        gate.region_decision(RailRegion::Spei),
        RegionDecision {
            enabled: true,
            source: SwitchSource::Default,
        }
    );

    let epoch10: WireConfig =
        serde_json::from_str(UPI_ON_EPOCH10_WIRE_JSON).expect("epoch 10 wire JSON parses");
    gate.apply_wire(&epoch10, 1_100).expect("epoch 10 applies");
    assert_eq!(
        gate.region_decision(RailRegion::Upi),
        RegionDecision {
            enabled: true,
            source: SwitchSource::Cloud,
        }
    );
}
