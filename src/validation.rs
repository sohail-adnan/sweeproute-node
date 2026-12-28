//! Invoice-style input validation (garde), feature `validation`, off by default.
//!
//! All field rules are garde derive rules: no hand-rolled validation
//! replaces the library. This module only maps garde's report into one
//! clear error shape (`ValidationError`) for callers to return.

use garde::Validate;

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
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidationError {
    message: String,
}

impl ValidationError {
    /// The garde report text describing every failed field.
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl std::fmt::Display for ValidationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "invalid invoice input: {}", self.message)
    }
}

impl std::error::Error for ValidationError {}

impl From<garde::Report> for ValidationError {
    fn from(report: garde::Report) -> Self {
        Self {
            message: report.to_string(),
        }
    }
}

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
            assert!(!err.message().is_empty());
        }
    }

    #[test]
    fn feature_off_dep() {
        let toml = std::fs::read_to_string("Cargo.toml").unwrap_or_default();
        assert!(toml.contains("validation ="), "validation feature declared");
        assert!(
            toml.contains("garde = { version = \"=0.23.0\""),
            "garde dependency must be declared"
        );
        assert!(
            toml.contains("default-features = false, optional = true, features = [\"derive\""),
            "garde dependency must be optional so the feature-off tree excludes it"
        );
    }
}
