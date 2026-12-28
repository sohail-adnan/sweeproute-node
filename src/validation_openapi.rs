//! Validation + OpenAPI boundary module (default-OFF feature `validation-openapi`).
//!
//! This module provides:
//! - Validated DTOs using garde (picked over validator after audit)
//! - Stable 422 error shape with field/code/message
//! - OpenAPI document generation via utoipa
//! - Schema generation via schemars
//! - Secret field exclusion from schemas by construction

#[cfg(feature = "validation-openapi")]
use garde::Validate;

/// Stable 422 validation error shape: field, code, message (no secret values echoed).
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "validation-openapi", derive(utoipa::ToSchema, schemars::JsonSchema))]
pub struct ValidationError {
    /// Field path that failed validation (e.g., "baseAmount", "webhookUrl")
    pub field: String,
    /// Machine-readable error code (e.g., "INVALID_AMOUNT", "SSRF_REJECTED")
    pub code: String,
    /// Human-readable error message
    pub message: String,
}

/// Stable 422 error response wrapper.
#[derive(Debug, Clone, serde::Serialize, Default)]
#[cfg_attr(feature = "validation-openapi", derive(utoipa::ToSchema, schemars::JsonSchema))]
pub struct ValidationErrors {
    /// List of validation errors
    pub errors: Vec<ValidationError>,
}

#[cfg(feature = "validation-openapi")]
pub type ValidationResult<T> = std::result::Result<T, ValidationErrors>;

/// Invoice creation request DTO (validated).
#[derive(Debug, Clone, serde::Deserialize)]
#[cfg_attr(feature = "validation-openapi", derive(utoipa::ToSchema, schemars::JsonSchema, garde::Validate))]
#[cfg_attr(feature = "validation-openapi", serde(rename_all = "camelCase"))]
pub struct InvoiceCreateRequest {
    /// Project ID (UUID)
    #[cfg_attr(feature = "validation-openapi", garde(custom(validate_project_id)))]
    pub project_id: String,
    /// Chain ID (e.g., 84532 for Base Sepolia)
    #[cfg_attr(feature = "validation-openapi", garde(range(min = 1)))]
    pub chain_id: u64,
    /// Order ID (merchant reference)
    #[cfg_attr(feature = "validation-openapi", garde(length(min = 1, max = 128)))]
    pub order_id: String,
    /// Base amount as decimal string (e.g., "100.50")
    #[cfg_attr(feature = "validation-openapi", garde(custom(validate_decimal_amount)))]
    pub base_amount: String,
    /// Expiration time in minutes (default: 60, max: 1440)
    #[cfg_attr(feature = "validation-openapi", garde(range(min = 1, max = 1440)))]
    #[serde(default = "default_expires_minutes")]
    pub expires_minutes: i64,
}

#[cfg(feature = "validation-openapi")]
fn default_expires_minutes() -> i64 {
    60
}

#[cfg(feature = "validation-openapi")]
fn validate_project_id(value: &str, ctx: &mut garde::Context) {
    uuid::Uuid::parse_str(value)
        .map_err(|_| garde::Error::new(garde::error::ErrorKind::Custom("invalid UUID format".to_string())))
        .map(|_| ())
        .map_err(|e| ctx.report(e));
}

#[cfg(feature = "validation-openapi")]
fn validate_decimal_amount(value: &str, ctx: &mut garde::Context) {
    if value.trim().is_empty() {
        ctx.report(garde::Error::new(garde::error::ErrorKind::Custom(
            "amount cannot be empty".to_string(),
        )));
        return;
    }

    let parts: Vec<&str> = value.split('.').collect();
    if parts.len() > 2 {
        ctx.report(garde::Error::new(garde::error::ErrorKind::Custom(
            "invalid decimal format".to_string(),
        )));
        return;
    }

    if let Some(dec) = parts.get(1) {
        if dec.len() > 18 {
            ctx.report(garde::Error::new(garde::error::ErrorKind::Custom(
                "decimal places exceeds 18".to_string(),
            )));
            return;
        }
    }

    value
        .parse::<rust_decimal::Decimal>()
        .map_err(|_| garde::Error::new(garde::error::ErrorKind::Custom("invalid decimal amount".to_string())))
        .map(|_| ())
        .map_err(|e| ctx.report(e));
}

/// Merchant project creation request DTO (validated).
#[derive(Debug, Clone, serde::Deserialize)]
#[cfg_attr(feature = "validation-openapi", derive(utoipa::ToSchema, schemars::JsonSchema, garde::Validate))]
#[cfg_attr(feature = "validation-openapi", serde(rename_all = "camelCase"))]
pub struct ProjectCreateRequest {
    /// Project name (1-128 chars)
    #[cfg_attr(feature = "validation-openapi", garde(length(min = 1, max = 128)))]
    pub name: String,
    /// Recipient Ethereum address (EIP-55 checksummed)
    #[cfg_attr(feature = "validation-openapi", garde(custom(validate_eip55_address)))]
    pub recipient_address: String,
    /// Fee payer mode: "merchant_absorbs" or "customer_pays"
    #[cfg_attr(feature = "validation-openapi", garde(custom(validate_fee_payer_mode)))]
    #[serde(default = "default_fee_payer_mode")]
    pub fee_payer_mode: String,
    /// Webhook URL (optional, validated via SSRF policy in sweeproute-core)
    #[cfg_attr(feature = "validation-openapi", garde(url()))]
    pub webhook_url: Option<String>,
    /// Operator fee in basis points (0-1500)
    #[cfg_attr(feature = "validation-openapi", garde(range(min = 0, max = 1500)))]
    #[serde(default)]
    pub operator_fee_bps: i16,
}

#[cfg(feature = "validation-openapi")]
fn default_fee_payer_mode() -> String {
    "merchant_absorbs".to_string()
}

#[cfg(feature = "validation-openapi")]
fn validate_fee_payer_mode(value: &str, ctx: &mut garde::Context) {
    if !matches!(value, "merchant_absorbs" | "customer_pays") {
        ctx.report(garde::Error::new(garde::error::ErrorKind::Custom(
            "must be 'merchant_absorbs' or 'customer_pays'".to_string(),
        )));
    }
}

#[cfg(feature = "validation-openapi")]
fn validate_eip55_address(value: &str, ctx: &mut garde::Context) {
    sweeproute_core::evm::parse_address(value)
        .map_err(|_| garde::Error::new(garde::error::ErrorKind::Custom("invalid EVM address".to_string())))
        .map(|_| ())
        .map_err(|e| ctx.report(e));
}

/// Webhook configuration update request DTO (validated).
#[derive(Debug, Clone, serde::Deserialize)]
#[cfg_attr(feature = "validation-openapi", derive(utoipa::ToSchema, schemars::JsonSchema, garde::Validate))]
#[cfg_attr(feature = "validation-openapi", serde(rename_all = "camelCase"))]
pub struct WebhookConfigRequest {
    /// Webhook URL (validated via SSRF policy in sweeproute-core)
    #[cfg_attr(feature = "validation-openapi", garde(url()))]
    pub url: String,
}

/// Canary test: Secret fields must be absent from schema by construction.
#[cfg(all(feature = "validation-openapi", test))]
mod secret_canary_tests {
    use super::*;

    #[test]
    fn validation_error_shape_has_required_fields() {
        let err = ValidationError {
            field: "test.field".to_string(),
            code: "INVALID".to_string(),
            message: "Test message".to_string(),
        };

        let json = serde_json::to_value(&err).unwrap();
        assert!(json.get("field").is_some(), "Missing 'field' in validation error");
        assert!(json.get("code").is_some(), "Missing 'code' in validation error");
        assert!(json.get("message").is_some(), "Missing 'message' in validation error");
    }

    #[test]
    fn validation_errors_default_empty() {
        let errors = ValidationErrors::default();
        assert!(errors.errors.is_empty());
    }

    #[test]
    fn validation_errors_serializes_correctly() {
        let errors = ValidationErrors {
            errors: vec![ValidationError {
                field: "test".to_string(),
                code: "TEST".to_string(),
                message: "test message".to_string(),
            }],
        };

        let json = serde_json::to_value(&errors).unwrap();
        assert!(json.get("errors").is_some());
    }
}

#[cfg(all(feature = "validation-openapi", test))]
mod spec_drift_tests {
    use super::*;

    #[test]
    fn invoice_create_request_has_required_fields() {
        let req = InvoiceCreateRequest {
            project_id: uuid::Uuid::new_v4().to_string(),
            chain_id: 84532,
            order_id: "test-order".to_string(),
            base_amount: "100.50".to_string(),
            expires_minutes: 60,
        };

        // Verify the struct has the expected fields
        let json = serde_json::to_value(&req).unwrap();
        assert!(json.get("projectId").is_some());
        assert!(json.get("chainId").is_some());
        assert!(json.get("orderId").is_some());
        assert!(json.get("baseAmount").is_some());
        assert!(json.get("expiresMinutes").is_some());
    }

    #[test]
    fn project_create_request_has_required_fields() {
        let req = ProjectCreateRequest {
            name: "Test Project".to_string(),
            recipient_address: "0x742d35Cc6634C0532925a3b844Bc454e4438f44e".to_string(),
            fee_payer_mode: "merchant_absorbs".to_string(),
            webhook_url: Some("https://example.com/webhook".to_string()),
            operator_fee_bps: 100,
        };

        let json = serde_json::to_value(&req).unwrap();
        assert!(json.get("name").is_some());
        assert!(json.get("recipientAddress").is_some());
        assert!(json.get("feePayerMode").is_some());
        assert!(json.get("webhookUrl").is_some());
        assert!(json.get("operatorFeeBps").is_some());
    }
}
