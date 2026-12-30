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
