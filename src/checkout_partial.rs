//! Checkout partial / overpayment policy (feature
//! `checkout-partial`, off by default: no policy types and no
//! behaviour change in a default or minimal build).
//!
//! Scope of this packet is the pure policy only: classify one
//! payment against the gross amount of its invoice as exact,
//! underpaid, overpaid, or paid after the invoice expired.
//! There is no database write, no API route, no checkout page
//! and no money movement here; a caller persists or acts on the
//! classification in its own packet.
//!
//! Money is integer minor units only (`i64`, for example cents).
//! No float is used anywhere in this module, so a classification
//! can never drift by rounding. This module adds no new library:
//! the policy is thin domain glue over `std` arithmetic with
//! checked subtraction, and money/security logic that already
//! lives in `sweeproute-core` (fees, splits) is not reimplemented
//! here — this module only compares two amounts a caller gives it.
//!
//! Fail-closed contract: a non-positive invoice gross, a zero
//! payment, or a negative payment is refused with
//! [`CheckoutPartialError`] and no classification exists. Expiry
//! is checked first after amount validation, so a late payment is
//! reported as expired even when its amount is also short or over.

use std::fmt;

/// How one payment stands against the gross amount of its invoice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaymentClassification {
    /// The payment equals the invoice gross exactly.
    Exact {
        /// Amount paid, in integer minor units.
        paid_minor: i64,
    },
    /// The payment is below the invoice gross.
    Underpaid {
        /// Amount paid, in integer minor units.
        paid_minor: i64,
        /// Amount still owed: gross minus paid, always positive.
        shortfall_minor: i64,
    },
    /// The payment is above the invoice gross.
    Overpaid {
        /// Amount paid, in integer minor units.
        paid_minor: i64,
        /// Amount paid beyond the gross: paid minus gross, always
        /// positive.
        excess_minor: i64,
    },
    /// The payment arrived after the invoice expiry time. The
    /// amounts are carried for the caller's refund / review path;
    /// this module decides nothing about that path.
    ExpiredPayment {
        /// Amount paid, in integer minor units.
        paid_minor: i64,
        /// Invoice gross the payment was compared with.
        gross_minor: i64,
        /// Unix second at which the invoice expired.
        expires_at_unix: i64,
        /// Unix second at which the payment arrived.
        paid_at_unix: i64,
    },
}

/// Classify `paid_minor` against an invoice of `gross_minor`.
///
/// `expires_at_unix` is the last Unix second at which a payment is
/// on time: a payment at exactly that second is on time, a payment
/// after it is [`PaymentClassification::ExpiredPayment`].
pub fn classify_payment(
    gross_minor: i64,
    paid_minor: i64,
    expires_at_unix: i64,
    paid_at_unix: i64,
) -> Result<PaymentClassification, CheckoutPartialError> {
    if gross_minor <= 0 {
        return Err(CheckoutPartialError::NonPositiveGross { gross_minor });
    }
    if paid_minor == 0 {
        return Err(CheckoutPartialError::ZeroPayment);
    }
    if paid_minor < 0 {
        return Err(CheckoutPartialError::NegativePayment { paid_minor });
    }
    if paid_at_unix > expires_at_unix {
        return Ok(PaymentClassification::ExpiredPayment {
            paid_minor,
            gross_minor,
            expires_at_unix,
            paid_at_unix,
        });
    }
    match paid_minor.cmp(&gross_minor) {
        std::cmp::Ordering::Equal => Ok(PaymentClassification::Exact { paid_minor }),
        std::cmp::Ordering::Less => Ok(PaymentClassification::Underpaid {
            paid_minor,
            shortfall_minor: gross_minor
                .checked_sub(paid_minor)
                .ok_or(CheckoutPartialError::AmountOverflow)?,
        }),
        std::cmp::Ordering::Greater => Ok(PaymentClassification::Overpaid {
            paid_minor,
            excess_minor: paid_minor
                .checked_sub(gross_minor)
                .ok_or(CheckoutPartialError::AmountOverflow)?,
        }),
    }
}

/// Why a payment could not be classified. Every variant is a
/// refusal: no classification is produced.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckoutPartialError {
    /// The invoice gross was zero or negative.
    NonPositiveGross {
        /// The refused gross amount, in integer minor units.
        gross_minor: i64,
    },
    /// The payment amount was zero.
    ZeroPayment,
    /// The payment amount was negative.
    NegativePayment {
        /// The refused payment amount, in integer minor units.
        paid_minor: i64,
    },
    /// A checked amount subtraction overflowed.
    AmountOverflow,
}

impl fmt::Display for CheckoutPartialError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NonPositiveGross { gross_minor } => {
                write!(f, "invoice gross must be positive, got {gross_minor}")
            }
            Self::ZeroPayment => f.write_str("payment amount must not be zero"),
            Self::NegativePayment { paid_minor } => {
                write!(f, "payment amount must not be negative, got {paid_minor}")
            }
            Self::AmountOverflow => f.write_str("payment amount arithmetic overflowed"),
        }
    }
}

impl std::error::Error for CheckoutPartialError {}

#[cfg(test)]
mod tests;
