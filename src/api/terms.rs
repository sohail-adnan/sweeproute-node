//! Deposit-terms helpers for the HTTP API (split from `api.rs` for the
//! Rust quality-gate file-size ratchet; behaviour unchanged).

use serde::Deserialize;
use sweeproute_core::constants::{MAX_PLATFORM_FEE_BPS, MAX_PLATFORM_FLAT_USD_MICROS};
use sweeproute_core::evm::{Address, ZERO_ADDRESS};
use uuid::Uuid;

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

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct CreatePaymentReq {
    pub(super) project_id: Uuid,
    pub(super) chain_id: u64,
    pub(super) order_id: String,
    pub(super) base_amount: String,
    #[serde(default = "default_exp")]
    pub(super) expires_minutes: i64,
}
pub(super) fn default_exp() -> i64 {
    30
}

pub(super) struct ResolvedInvoiceFees {
    pub(super) customer_pays: bool,
    pub(super) operator_fee_bps: u16,
    pub(super) operator_collector: Address,
    pub(super) flat_fee_usd_micros: u32,
    pub(super) platform_fee_bps: u16,
}

pub(super) fn resolve_invoice_fees(
    fee_payer_mode: &str,
    operator_fee_bps: i16,
    tenant_collector: Address,
) -> Result<ResolvedInvoiceFees, &'static str> {
    let customer_pays = match fee_payer_mode {
        "merchant_absorbs" => false,
        "customer_pays" => true,
        _ => return Err("project has invalid feePayerMode"),
    };
    let operator_fee_bps = operator_fee_bps.max(0) as u16;
    Ok(ResolvedInvoiceFees {
        customer_pays,
        operator_fee_bps,
        operator_collector: effective_operator_collector(tenant_collector, operator_fee_bps),
        flat_fee_usd_micros: MAX_PLATFORM_FLAT_USD_MICROS,
        platform_fee_bps: MAX_PLATFORM_FEE_BPS,
    })
}
