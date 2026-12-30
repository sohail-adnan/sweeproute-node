//! The node's one construction of a shared-core fee split
//! request (CORE-1). The sweep batch builder quotes with it,
//! and the fee auto-sweep accrual (C46) recomputes the
//! platform fee of a confirmed batch from the same stored
//! terms, so the two can never drift apart. This module is
//! deliberately feature-free: the batch builder sits behind
//! `sweeper` while the accrual sits behind
//! `fiat` + `wallet-registry`, and neither may depend on the
//! other's feature. Pure: fee quotes live in shared core.

use sweeproute_core::fees::{quote_split, SplitQuote, SplitRequest};

/// The fee split for one set of locked deposit terms,
/// quoted by shared core (CORE-1): the flat platform fee
/// plus the basis-point shares, exactly as the factory
/// contract settles them on chain.
pub fn split_for_terms(
    amount: u128,
    token_decimals: u8,
    flat_fee_usd_micros: u32,
    platform_fee_bps: u16,
    operator_fee_bps: u16,
    has_operator: bool,
) -> Result<SplitQuote, String> {
    quote_split(&SplitRequest {
        amount,
        token_decimals,
        flat_fee_usd_micros,
        platform_fee_bps,
        operator_fee_bps,
        has_operator,
        customer_pays: false,
    })
    .map_err(|e| e.to_string())
}
