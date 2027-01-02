//! Deposit-terms helpers for the HTTP API (split from `api.rs` for the
//! Rust quality-gate file-size ratchet; behaviour unchanged).

use serde::Deserialize;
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

#[derive(Deserialize, schemars::JsonSchema, utoipa::ToSchema)]
#[cfg_attr(feature = "validation", derive(garde::Validate))]
#[serde(rename_all = "camelCase")]
pub(super) struct CreatePaymentReq {
    #[cfg_attr(feature = "validation", garde(skip))]
    pub(super) project_id: Uuid,
    #[cfg_attr(feature = "validation", garde(skip))]
    pub(super) chain_id: u64,
    #[cfg_attr(feature = "validation", garde(length(min = 1, max = 128)))]
    pub(super) order_id: String,
    #[cfg_attr(
        feature = "validation",
        garde(custom(crate::validation::valid_base_amount))
    )]
    pub(super) base_amount: String,
    #[serde(default = "default_exp")]
    #[cfg_attr(feature = "validation", garde(skip))]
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

#[cfg(test)]
pub(super) fn resolve_invoice_fees(
    fee_payer_mode: &str,
    operator_fee_bps: i16,
    tenant_collector: Address,
) -> Result<ResolvedInvoiceFees, &'static str> {
    resolve_invoice_fees_with_signed(fee_payer_mode, operator_fee_bps, tenant_collector, None)
}

/// Invoice fee terms: a verified signed config (core-locked terms)
/// wins over local defaults for platform flat/bps and the operator
/// markup, so tiers and overrides actually reach invoice creation.
/// Standalone (no signed terms) keeps the platform default flat/bps
/// and the project operator fee. Locked values are copied into the
/// deposit terms, so a newer config never reprices an old deposit.
pub(super) fn resolve_invoice_fees_with_signed(
    fee_payer_mode: &str,
    operator_fee_bps: i16,
    tenant_collector: Address,
    signed: Option<sweeproute_core::signedconfig::LockedFeeTerms>,
) -> Result<ResolvedInvoiceFees, &'static str> {
    let customer_pays = match fee_payer_mode {
        "merchant_absorbs" => false,
        "customer_pays" => true,
        _ => return Err("project has invalid feePayerMode"),
    };
    let (flat_fee_usd_micros, platform_fee_bps, operator_fee_bps) = match signed {
        Some(locked) => (
            locked.terms.flat_micros,
            locked.terms.platform_bps,
            locked.terms.operator_markup_bps,
        ),
        None => (
            sweeproute_core::signedconfig::PLATFORM_DEFAULT_TERMS.flat_micros,
            sweeproute_core::signedconfig::PLATFORM_DEFAULT_TERMS.platform_bps,
            operator_fee_bps.max(0) as u16,
        ),
    };
    Ok(ResolvedInvoiceFees {
        customer_pays,
        operator_fee_bps,
        operator_collector: effective_operator_collector(tenant_collector, operator_fee_bps),
        flat_fee_usd_micros,
        platform_fee_bps,
    })
}
