//! Tests for the checkout partial / overpayment policy.

use super::{classify_payment, CheckoutPartialError, PaymentClassification};

const GROSS: i64 = 10_000;
const EXPIRES: i64 = 1_700_000_000;
const ON_TIME: i64 = 1_699_999_999;

#[test]
fn an_exact_payment_is_exact() {
    assert_eq!(
        classify_payment(GROSS, GROSS, EXPIRES, ON_TIME),
        Ok(PaymentClassification::Exact { paid_minor: GROSS })
    );
    // A payment at the exact expiry second is still on time.
    assert_eq!(
        classify_payment(GROSS, GROSS, EXPIRES, EXPIRES),
        Ok(PaymentClassification::Exact { paid_minor: GROSS })
    );
}

#[test]
fn an_underpayment_reports_the_shortfall() {
    assert_eq!(
        classify_payment(GROSS, 7_500, EXPIRES, ON_TIME),
        Ok(PaymentClassification::Underpaid {
            paid_minor: 7_500,
            shortfall_minor: 2_500,
        })
    );
}

#[test]
fn an_overpayment_reports_the_excess() {
    assert_eq!(
        classify_payment(GROSS, 12_345, EXPIRES, ON_TIME),
        Ok(PaymentClassification::Overpaid {
            paid_minor: 12_345,
            excess_minor: 2_345,
        })
    );
}

#[test]
fn a_payment_after_expiry_is_expired_even_when_exact() {
    assert_eq!(
        classify_payment(GROSS, GROSS, EXPIRES, EXPIRES + 1),
        Ok(PaymentClassification::ExpiredPayment {
            paid_minor: GROSS,
            gross_minor: GROSS,
            expires_at_unix: EXPIRES,
            paid_at_unix: EXPIRES + 1,
        })
    );
}

#[test]
fn zero_and_negative_amounts_are_refused() {
    assert_eq!(
        classify_payment(GROSS, 0, EXPIRES, ON_TIME),
        Err(CheckoutPartialError::ZeroPayment)
    );
    assert_eq!(
        classify_payment(GROSS, -1, EXPIRES, ON_TIME),
        Err(CheckoutPartialError::NegativePayment { paid_minor: -1 })
    );
    assert_eq!(
        classify_payment(0, GROSS, EXPIRES, ON_TIME),
        Err(CheckoutPartialError::NonPositiveGross { gross_minor: 0 })
    );
    assert_eq!(
        classify_payment(-5, GROSS, EXPIRES, ON_TIME),
        Err(CheckoutPartialError::NonPositiveGross { gross_minor: -5 })
    );
}
