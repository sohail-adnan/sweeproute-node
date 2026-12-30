//! C42 per-region fiat rail switches: the gate-side adapter
//! around core's one resolution rule (`resolve_region`, core
//! CORE-16.E10). The signed config is the only authority once
//! a verified config is cached; the central-config local
//! fallback (`FIAT_REGION_*`) applies only before that, and a
//! region nobody decided about is on. This module owns no
//! policy of its own: it only reads the cached config and the
//! central config and hands both to core.

use sweeproute_core::signedconfig::{resolve_region, RailRegion, RegionDecision, SignedConfig};

use super::SignedConfigGate;

/// Pure adapter over core's resolution rule, kept separate
/// from the gate so the authority matrix is unit-testable
/// with struct-built configs (the node holds no signing keys,
/// so handler-level signed fixtures cannot be minted here).
#[cfg_attr(not(feature = "fiat"), allow(dead_code))]
pub(crate) fn decide_region(
    signed: Option<&SignedConfig>,
    region: RailRegion,
    local: Option<bool>,
) -> RegionDecision {
    resolve_region(signed, region, local)
}

impl SignedConfigGate {
    /// The effective switch state for one region: the cached
    /// verified signed config when one exists (a disabled gate
    /// has none), plus the central-config local fallback.
    #[cfg_attr(not(feature = "fiat"), allow(dead_code))]
    #[must_use]
    pub fn region_decision(&self, region: RailRegion) -> RegionDecision {
        let local = self.local_fallback(region);
        match &self.inner {
            None => decide_region(None, region, local),
            Some(inner) => match inner.state.lock() {
                Ok(state) => decide_region(state.cache.config(), region, local),
                Err(_) => decide_region(None, region, local),
            },
        }
    }

    #[cfg_attr(not(feature = "fiat"), allow(dead_code))]
    fn local_fallback(&self, region: RailRegion) -> Option<bool> {
        if let Ok(map) = self.local_override.lock() {
            let idx = region.bit().trailing_zeros() as usize;
            if let Some(value) = map.get(idx).copied().flatten() {
                return Some(value);
            }
        }
        crate::config::settings().fiat_region_local(region)
    }

    /// Test seam: stand in for the central-config local value
    /// of one region, so handler tests can flip a region off
    /// mid-flow (an in-flight instruction must still complete)
    /// without process-global config state.
    #[cfg(test)]
    #[cfg_attr(not(feature = "fiat"), allow(dead_code))]
    pub(crate) fn set_local_fallback(&self, region: RailRegion, value: Option<bool>) {
        let idx = region.bit().trailing_zeros() as usize;
        if let Ok(mut map) = self.local_override.lock() {
            map[idx] = value;
        }
    }
}
