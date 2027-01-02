//! Input validation (garde), feature `validation`.
//!
//! All field rules are garde rules: no hand-rolled validation
//! replaces the library. The merchant API validates its request
//! structs with the custom rules below (enabled by the
//! `merchant-api` feature); each rule returns the exact error text
//! the hand-rolled check it replaced returned, and
//! `first_validation_error` maps a garde report to that single
//! first error for the wire.

#[cfg(test)]
use garde::Validate;
use sweeproute_core::constants::MAX_OPERATOR_FEE_BPS;

/// garde rule: fee payer mode is one of the two wire values, with
/// the exact error text the hand-rolled check returned.
#[allow(clippy::trivially_copy_pass_by_ref)] // garde custom-rule signature is (&value, &ctx)
pub fn valid_fee_payer_mode(value: &str, _ctx: &()) -> garde::Result {
    if matches!(value, "merchant_absorbs" | "customer_pays") {
        Ok(())
    } else {
        Err(garde::Error::new(
            "feePayerMode must be merchant_absorbs or customer_pays",
        ))
    }
}

/// garde rule: operator fee inside core's `MAX_OPERATOR_FEE_BPS`
/// cap, with the exact error text the hand-rolled check returned.
#[allow(clippy::trivially_copy_pass_by_ref)] // garde custom-rule signature is (&value, &ctx)
pub fn valid_operator_fee_bps(value: &i16, _ctx: &()) -> garde::Result {
    if (0..=MAX_OPERATOR_FEE_BPS as i16).contains(value) {
        Ok(())
    } else {
        Err(garde::Error::new(format!(
            "operatorFeeBps must be 0..={MAX_OPERATOR_FEE_BPS}"
        )))
    }
}

/// garde rule: sweep fee status is one of the three wire values
/// (trimmed, as the hand-rolled check did), with its exact error
/// text.
#[cfg(feature = "sweeper")]
#[allow(clippy::trivially_copy_pass_by_ref)] // garde custom-rule signature is (&value, &ctx)
pub fn valid_fee_status(value: &str, _ctx: &()) -> garde::Result {
    if matches!(value.trim(), "planned" | "pending" | "live") {
        Ok(())
    } else {
        Err(garde::Error::new(
            "feeStatus must be planned, pending, or live",
        ))
    }
}

/// garde rule: invoice base amount parses as an unsigned integer
/// after trimming, exactly as invoice creation parsed it inline,
/// with the exact error text the inline parse returned.
#[allow(clippy::trivially_copy_pass_by_ref)] // garde custom-rule signature is (&value, &ctx)
pub fn valid_base_amount(value: &str, _ctx: &()) -> garde::Result {
    if value.trim().parse::<u128>().is_ok() {
        Ok(())
    } else {
        Err(garde::Error::new("invalid baseAmount"))
    }
}

/// First garde error message, so a failed request returns the same
/// single error the hand-rolled checks returned, in field order.
pub fn first_validation_error(report: garde::Report) -> String {
    match report.iter().next() {
        Some((_, e)) => e.to_string(),
        None => "invalid request".to_string(),
    }
}

/// Wire (camelCase) name for a garde field path on a converted
/// OpenAPI-boundary DTO. Unknown fields keep their path text, so a
/// new garde rule surfaces under its own name instead of being
/// silently renamed.
fn wire_field_name(path: &str) -> String {
    match path {
        "chain_id" => "chainId",
        "order_id" => "orderId",
        "base_amount" => "baseAmount",
        "expires_minutes" => "expiresMinutes",
        "project_id" => "projectId",
        other => return other.to_string(),
    }
    .to_string()
}

/// Stable machine code for a converted-DTO field's validation
/// failure. Codes are per field, never per value: the rejected
/// value is never echoed into the error body.
fn validation_error_code(field: &str) -> &'static str {
    match field {
        "baseAmount" => "invalid_amount",
        _ => "invalid_value",
    }
}

/// The December design's stable boundary-validation error shape
/// (N-O1): `{ "errors": [{ "field", "code", "message" }] }`, one
/// entry per failed garde rule, in field order. Served with HTTP
/// 422 by the converted OpenAPI route family. Garde's messages for
/// the converted DTO rules name the rule, never the rejected
/// value, so no secret or caller value is echoed back.
pub fn validation_error_body(report: garde::Report) -> serde_json::Value {
    let errors: Vec<serde_json::Value> = report
        .iter()
        .map(|(path, error)| {
            let field = wire_field_name(&path.to_string());
            serde_json::json!({
                "field": field,
                "code": validation_error_code(&field),
                "message": error.to_string(),
            })
        })
        .collect();
    serde_json::json!({ "errors": errors })
}

/// Invoice creation input, validated by garde before any invoice work.
///
/// - `amount_minor` must be positive: garde `range(min = 1)` on an
///   `i64`, so zero and negative amounts are both rejected.
/// - `recipient_address` must be an EVM-style address: garde `pattern`
///   (regex) rule, `0x` followed by exactly 40 hex characters.
/// - `customer_email` uses garde's `email` rule.
/// - `webhook_url` uses garde's `url` rule.
/// - `currency` uses garde's `length` rule (3-letter code shape is
///   enforced only as a bounded non-empty string here).
// Standalone invoice input from the original garde packet. No
// route consumes it yet, so it and its error shape are test-only
// and leave the production binary entirely.
#[cfg(test)]
#[derive(Debug, Clone, PartialEq, Eq, Validate)]
pub struct CreateInvoiceInput {
    #[garde(range(min = 1))]
    pub amount_minor: i64,
    #[garde(pattern("^0x[0-9a-fA-F]{40}$"))]
    pub recipient_address: String,
    #[garde(email)]
    pub customer_email: String,
    #[garde(url)]
    pub webhook_url: String,
    #[garde(length(min = 3, max = 3))]
    pub currency: String,
}

/// The single error shape every validation failure is mapped to.
#[cfg(test)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidationError {
    message: String,
}

#[cfg(test)]
impl ValidationError {
    /// The garde report text describing every failed field.
    pub fn message(&self) -> &str {
        &self.message
    }
}

#[cfg(test)]
impl std::fmt::Display for ValidationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "invalid invoice input: {}", self.message)
    }
}

#[cfg(test)]
impl std::error::Error for ValidationError {}

#[cfg(test)]
impl From<garde::Report> for ValidationError {
    fn from(report: garde::Report) -> Self {
        Self {
            message: report.to_string(),
        }
    }
}

#[cfg(test)]
impl CreateInvoiceInput {
    /// Validate with garde, mapping any failure to `ValidationError`.
    ///
    /// # Errors
    ///
    /// Returns `ValidationError` when any garde rule fails.
    pub fn try_validate(&self) -> Result<(), ValidationError> {
        garde::Validate::validate(self).map_err(ValidationError::from)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn valid_input() -> CreateInvoiceInput {
        CreateInvoiceInput {
            amount_minor: 1_000,
            recipient_address: "0x1000000000000000000000000000000000000001".to_string(),
            customer_email: "buyer@example.com".to_string(),
            webhook_url: "https://example.com/webhook".to_string(),
            currency: "USD".to_string(),
        }
    }

    #[test]
    fn valid_input_passes() {
        assert_eq!(valid_input().try_validate(), Ok(()));
    }

    #[test]
    fn zero_amount_rejected() {
        let input = CreateInvoiceInput {
            amount_minor: 0,
            ..valid_input()
        };
        let err = input.try_validate();
        assert!(err.is_err(), "zero amount must be rejected: {err:?}");
    }

    #[test]
    fn negative_amount_rejected() {
        let input = CreateInvoiceInput {
            amount_minor: -5,
            ..valid_input()
        };
        assert!(input.try_validate().is_err());
    }

    #[test]
    fn malformed_address_rejected() {
        for bad in [
            "not-an-address",
            "0x1234",
            "1000000000000000000000000000000000000001",
        ] {
            let input = CreateInvoiceInput {
                recipient_address: bad.to_string(),
                ..valid_input()
            };
            assert!(
                input.try_validate().is_err(),
                "malformed address must be rejected: {bad}"
            );
        }
    }

    #[test]
    fn malformed_email_and_url_rejected() {
        let bad_email = CreateInvoiceInput {
            customer_email: "not-an-email".to_string(),
            ..valid_input()
        };
        assert!(bad_email.try_validate().is_err());
        let bad_url = CreateInvoiceInput {
            webhook_url: "not a url".to_string(),
            ..valid_input()
        };
        assert!(bad_url.try_validate().is_err());
    }

    #[test]
    fn error_shape_is_single_and_readable() {
        let input = CreateInvoiceInput {
            amount_minor: 0,
            ..valid_input()
        };
        let result = input.try_validate();
        assert!(result.is_err(), "invalid input must produce an error");
        if let Err(err) = result {
            assert!(err.to_string().contains("invalid invoice input"));
            assert_ne!(err.message(), "");
        }
    }
}
