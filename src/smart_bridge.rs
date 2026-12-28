//! Smart Bridge quote validation, feature `smart-bridge`, off by
//! default.
//!
//! Thin validation layer for official bridge-provider quotes
//! (LI.FI / Across / Stargate class APIs). This module performs no
//! network calls and executes nothing: a provider adapter fetches a
//! quote, this module decides whether the quote is safe to act on,
//! and only a [`ValidatedQuote`] — a value that can only be created
//! by passing validation — may be handed to an execution adapter.
//!
//! The audit defect this fixes: the spread cap used to be checked
//! only on the quote-fetch path, so a quote object constructed or
//! replayed on the execution path bypassed the cap entirely, and the
//! provider-reported `spread_bps` was trusted even when the amounts
//! implied a larger spread. Now:
//! - validation is the single gate, and execution adapters accept
//!   only [`ValidatedQuote`];
//! - the effective spread is recomputed from the amounts with
//!   checked integer arithmetic and must also fit under the cap, so
//!   a provider cannot hide spread by misreporting the field;
//! - an expired or far-future quote is rejected;
//! - a failed or expired quote can never mark an invoice paid: this
//!   module has no invoice access at all, and validation failure is
//!   an `Err`, not a status.
//!
//! The mock provider exists only in tests (`#[cfg(test)]`), is
//! named `mock-testnet`, and its quotes still have to pass the same
//! validation as a real provider's.

/// A bridge quote as reported by a provider adapter. All amounts
/// are decimal strings in the token's smallest unit, exactly as the
/// provider sent them; nothing here trusts them yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeQuote {
    /// Amount the sender gives up, smallest unit.
    pub amount_in: String,
    /// Minimum amount the recipient receives, smallest unit.
    pub amount_out_min: String,
    /// Provider fee, smallest unit, already inside `amount_in`.
    pub provider_fee: String,
    /// Spread the provider claims, basis points. Untrusted: the
    /// effective spread is recomputed from the amounts.
    pub reported_spread_bps: u16,
    /// Quote expiry, Unix seconds.
    pub expiry_ts: u64,
    /// Provider identifier, for example `lifi` or `mock-testnet`.
    pub provider: String,
}

/// Operator limits every quote is validated against.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BridgePolicy {
    /// Maximum effective spread in basis points (100 = 1%).
    pub max_spread_bps: u16,
    /// Longest a quote may remain valid from validation time, in
    /// seconds; a quote expiring further out is rejected as
    /// implausible.
    pub max_quote_window_secs: u64,
}

impl Default for BridgePolicy {
    fn default() -> Self {
        Self {
            max_spread_bps: 50,
            max_quote_window_secs: 900,
        }
    }
}

/// Why a quote was rejected. Every variant is a refusal: there is
/// no path from a rejected quote to execution or payment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BridgeError {
    /// An amount field was empty, non-numeric or overflowed `u128`.
    InvalidAmount(&'static str),
    /// `amount_in` was zero.
    ZeroAmountIn,
    /// `amount_out_min` was zero: the recipient would get nothing.
    ZeroAmountOut,
    /// Fee plus minimum output exceed the input amount.
    AmountsInconsistent,
    /// Effective spread (recomputed from amounts) above the cap.
    SpreadAboveCap(u32),
    /// Provider-reported spread above the cap.
    ReportedSpreadAboveCap(u16),
    /// Quote expiry is at or before the validation time.
    QuoteExpired,
    /// Quote expiry is implausibly far in the future.
    QuoteExpiryTooFar,
}

impl std::fmt::Display for BridgeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidAmount(field) => write!(f, "invalid bridge quote amount: {field}"),
            Self::ZeroAmountIn => write!(f, "bridge quote amount_in is zero"),
            Self::ZeroAmountOut => write!(f, "bridge quote amount_out_min is zero"),
            Self::AmountsInconsistent => {
                write!(f, "bridge quote fee plus output exceed input")
            }
            Self::SpreadAboveCap(bps) => write!(f, "effective spread {bps} bps above cap"),
            Self::ReportedSpreadAboveCap(bps) => {
                write!(f, "reported spread {bps} bps above cap")
            }
            Self::QuoteExpired => write!(f, "bridge quote expired"),
            Self::QuoteExpiryTooFar => write!(f, "bridge quote expiry too far in future"),
        }
    }
}

impl std::error::Error for BridgeError {}

/// A quote that passed validation at a stated time. The fields are
/// private and there is no public constructor: holding a
/// `ValidatedQuote` is proof the checks ran. Execution adapters
/// must accept only this type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedQuote {
    quote: BridgeQuote,
    effective_spread_bps: u32,
    validated_at_ts: u64,
}

impl ValidatedQuote {
    /// The validated provider quote.
    #[must_use]
    pub fn quote(&self) -> &BridgeQuote {
        &self.quote
    }

    /// Spread recomputed from the amounts, basis points.
    #[must_use]
    pub fn effective_spread_bps(&self) -> u32 {
        self.effective_spread_bps
    }

    /// Unix time at which validation ran.
    #[must_use]
    pub fn validated_at_ts(&self) -> u64 {
        self.validated_at_ts
    }

    /// Whether the quote is a test-only mock quote. Mock quotes are
    /// never real executions; callers must not count them as
    /// successful bridges.
    #[must_use]
    pub fn is_test_only(&self) -> bool {
        self.quote.provider.starts_with("mock")
    }
}

fn parse_amount(raw: &str, field: &'static str) -> Result<u128, BridgeError> {
    if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_digit()) {
        return Err(BridgeError::InvalidAmount(field));
    }
    raw.parse::<u128>()
        .map_err(|_| BridgeError::InvalidAmount(field))
}

/// Validate a provider quote against the operator policy at time
/// `now_ts` (Unix seconds, supplied by the caller so this module
/// reads no clock itself).
///
/// Checks, in order: reported spread under the cap; amounts parse
/// as non-negative integers; input non-zero; output non-zero; fee
/// plus output do not exceed input; effective spread recomputed
/// from the amounts under the cap; expiry in the future and within
/// the allowed window.
///
/// # Errors
/// Returns the first failing [`BridgeError`]; a returned `Err` must
/// stop the flow — the quote is not executed and no invoice state
/// changes.
pub fn validate_quote(
    quote: &BridgeQuote,
    policy: &BridgePolicy,
    now_ts: u64,
) -> Result<ValidatedQuote, BridgeError> {
    if quote.reported_spread_bps > policy.max_spread_bps {
        return Err(BridgeError::ReportedSpreadAboveCap(
            quote.reported_spread_bps,
        ));
    }
    let amount_in = parse_amount(&quote.amount_in, "amount_in")?;
    let amount_out = parse_amount(&quote.amount_out_min, "amount_out_min")?;
    let fee = parse_amount(&quote.provider_fee, "provider_fee")?;
    if amount_in == 0 {
        return Err(BridgeError::ZeroAmountIn);
    }
    if amount_out == 0 {
        return Err(BridgeError::ZeroAmountOut);
    }
    let retained = fee
        .checked_add(amount_out)
        .ok_or(BridgeError::AmountsInconsistent)?;
    if retained > amount_in {
        return Err(BridgeError::AmountsInconsistent);
    }
    // Effective spread: what the sender loses beyond the explicit
    // fee, in basis points of the input. A provider reporting a low
    // spread while the amounts imply a high one is rejected here;
    // this is the check the old execution path skipped.
    let spread_amount = amount_in - amount_out;
    let effective_spread_bps = u32::try_from(spread_amount * 10_000 / amount_in)
        .map_err(|_| BridgeError::InvalidAmount("spread"))?;
    if effective_spread_bps > u32::from(policy.max_spread_bps) {
        return Err(BridgeError::SpreadAboveCap(effective_spread_bps));
    }
    if quote.expiry_ts <= now_ts {
        return Err(BridgeError::QuoteExpired);
    }
    if quote.expiry_ts > now_ts.saturating_add(policy.max_quote_window_secs) {
        return Err(BridgeError::QuoteExpiryTooFar);
    }
    Ok(ValidatedQuote {
        quote: quote.clone(),
        effective_spread_bps,
        validated_at_ts: now_ts,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_700_000_000;

    fn quote(
        reported: u16,
        amount_in: &str,
        amount_out: &str,
        fee: &str,
        expiry: u64,
    ) -> BridgeQuote {
        BridgeQuote {
            amount_in: amount_in.to_string(),
            amount_out_min: amount_out.to_string(),
            provider_fee: fee.to_string(),
            reported_spread_bps: reported,
            expiry_ts: expiry,
            provider: "lifi".to_string(),
        }
    }

    #[test]
    fn bridge_valid_quote_passes_with_recomputed_spread() {
        // In 1_000_000, fee 1_000, out 994_000: total loss 6_000 =
        // 60 bps... above the 50 bps default cap, so widen the cap.
        let policy = BridgePolicy {
            max_spread_bps: 100,
            ..BridgePolicy::default()
        };
        let validated = validate_quote(
            &quote(60, "1000000", "994000", "1000", NOW + 300),
            &policy,
            NOW,
        )
        .expect("valid quote");
        assert_eq!(validated.effective_spread_bps(), 60);
        assert!(!validated.is_test_only());
    }

    #[test]
    fn bridge_reported_spread_above_cap_rejected() {
        let result = validate_quote(
            &quote(500, "1000000", "995000", "0", NOW + 300),
            &BridgePolicy::default(),
            NOW,
        );
        assert_eq!(result, Err(BridgeError::ReportedSpreadAboveCap(500)));
    }

    #[test]
    fn bridge_hidden_spread_bypassing_reported_field_rejected() {
        // The bypass: provider reports 10 bps but the amounts imply
        // a 500 bps loss. The old execution path trusted the field;
        // validation must recompute and refuse.
        let result = validate_quote(
            &quote(10, "1000000", "950000", "0", NOW + 300),
            &BridgePolicy::default(),
            NOW,
        );
        assert_eq!(result, Err(BridgeError::SpreadAboveCap(500)));
    }

    #[test]
    fn bridge_expired_and_far_future_quotes_rejected() {
        let policy = BridgePolicy::default();
        let expired = validate_quote(&quote(10, "1000000", "999000", "0", NOW - 1), &policy, NOW);
        assert_eq!(expired, Err(BridgeError::QuoteExpired));
        let far = validate_quote(
            &quote(10, "1000000", "999000", "0", NOW + 86_400),
            &policy,
            NOW,
        );
        assert_eq!(far, Err(BridgeError::QuoteExpiryTooFar));
    }

    #[test]
    fn bridge_inconsistent_and_zero_amounts_rejected() {
        let policy = BridgePolicy::default();
        assert_eq!(
            validate_quote(&quote(10, "0", "0", "0", NOW + 60), &policy, NOW),
            Err(BridgeError::ZeroAmountIn)
        );
        assert_eq!(
            validate_quote(&quote(10, "1000", "0", "0", NOW + 60), &policy, NOW),
            Err(BridgeError::ZeroAmountOut)
        );
        assert_eq!(
            validate_quote(&quote(10, "1000", "900", "200", NOW + 60), &policy, NOW),
            Err(BridgeError::AmountsInconsistent)
        );
        assert_eq!(
            validate_quote(&quote(10, "10x0", "900", "0", NOW + 60), &policy, NOW),
            Err(BridgeError::InvalidAmount("amount_in"))
        );
    }

    /// Test-only mock provider. It exists solely so tests can
    /// produce quotes without a network; production code has no
    /// mock and a mock quote is flagged `is_test_only`.
    struct MockTestnetProvider;

    impl MockTestnetProvider {
        fn quote(amount: u128) -> BridgeQuote {
            // 10 bps total loss, no separate fee.
            let out = amount - amount / 1_000;
            BridgeQuote {
                amount_in: amount.to_string(),
                amount_out_min: out.to_string(),
                provider_fee: "0".to_string(),
                reported_spread_bps: 10,
                expiry_ts: NOW + 300,
                provider: "mock-testnet".to_string(),
            }
        }
    }

    #[test]
    fn bridge_mock_quote_is_labelled_test_only() {
        let validated = validate_quote(
            &MockTestnetProvider::quote(1_000_000),
            &BridgePolicy::default(),
            NOW,
        )
        .expect("mock quote validates");
        assert!(validated.is_test_only());
        assert_eq!(validated.effective_spread_bps(), 10);
    }
}
