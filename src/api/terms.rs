//! Deposit-terms helpers for the HTTP API (split from `api.rs` for the
//! Rust quality-gate file-size ratchet; behaviour unchanged).

use sweeproute_core::evm::{Address, ZERO_ADDRESS};

/// Operator collector committed in the deposit terms (C21.E4): zero when
/// no operator fee is charged, because core/Solidity quote a collector
/// present with 0 operator bps as unsweepable.
pub(super) fn effective_operator_collector(collector: Address, operator_fee_bps: u16) -> Address {
    if operator_fee_bps == 0 {
        ZERO_ADDRESS
    } else {
        collector
    }
}
