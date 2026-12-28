//! Bitcoin API routes for watch-only wallet operations.
//!
//! This module provides REST API endpoints for:
//! - Getting invoice addresses
//! - Checking payment confirmations
//!
//! All operations are testnet-only and watch-only (no signing).

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
    response::IntoResponse,
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use tokio::sync::RwLock;

use crate::bitcoin::{BitcoinError as CoreBitcoinError, BitcoinWallet, ConfirmationStatus};

/// Shared Bitcoin wallet state.
pub type SharedBitcoinWallet = Arc<RwLock<Option<BitcoinWallet>>>;

/// Request to get a new invoice address.
#[derive(Debug, Deserialize)]
pub struct GetInvoiceAddressRequest {
    /// Unique invoice identifier
    pub invoice_id: String,
}

/// Response with a new invoice address.
#[derive(Debug, Serialize)]
pub struct InvoiceAddressResponse {
    /// The invoice ID
    pub invoice_id: String,
    /// The generated Bitcoin testnet address
    pub address: String,
}

/// Response with payment confirmation status.
#[derive(Debug, Serialize)]
pub struct PaymentConfirmationResponse {
    /// The invoice ID
    pub invoice_id: String,
    /// Whether payment has been made
    pub is_paid: bool,
    /// Whether payment has required confirmations
    pub is_confirmed: bool,
    /// Number of confirmations
    pub confirmations: u32,
    /// The invoice address
    pub address: String,
}

/// Error response for Bitcoin operations.
#[derive(Debug, Serialize)]
pub struct BitcoinErrorResponse {
    /// Error message
    pub error: String,
}

/// Convert Bitcoin module errors to HTTP responses.
impl IntoResponse for CoreBitcoinError {
    fn into_response(self) -> axum::response::Response {
        let (status, message) = match self {
            CoreBitcoinError::ConfigError(msg) => (StatusCode::BAD_REQUEST, msg),
            CoreBitcoinError::WalletError(msg) => (StatusCode::INTERNAL_SERVER_ERROR, msg),
            CoreBitcoinError::DatabaseError(msg) => (StatusCode::INTERNAL_SERVER_ERROR, msg),
            CoreBitcoinError::SyncError(msg) => (StatusCode::INTERNAL_SERVER_ERROR, msg),
            CoreBitcoinError::MainnetForbidden => (
                StatusCode::FORBIDDEN,
                "Mainnet is forbidden (testnet only)".to_string(),
            ),
            CoreBitcoinError::PrivateKeyInDescriptor => (
                StatusCode::FORBIDDEN,
                "Descriptor contains private keys (watch-only violation)".to_string(),
            ),
            CoreBitcoinError::InvalidConfirmationRequirement => (
                StatusCode::BAD_REQUEST,
                "Invalid confirmation requirement".to_string(),
            ),
            CoreBitcoinError::WalletNotAvailable => (
                StatusCode::SERVICE_UNAVAILABLE,
                "Bitcoin wallet not available".to_string(),
            ),
            CoreBitcoinError::EsploraNotAvailable => (
                StatusCode::SERVICE_UNAVAILABLE,
                "Esplora client not available".to_string(),
            ),
            CoreBitcoinError::InvoiceNotFound => {
                (StatusCode::NOT_FOUND, "Invoice not found".to_string())
            }
        };

        (status, Json(BitcoinErrorResponse { error: message })).into_response()
    }
}

/// GET /api/bitcoin/address/:invoice_id
///
/// Generate or retrieve the Bitcoin address for an invoice.
/// Each invoice gets a unique address (no address reuse).
pub async fn get_invoice_address(
    State(wallet): State<SharedBitcoinWallet>,
    Path(invoice_id): Path<String>,
) -> Result<Json<InvoiceAddressResponse>, CoreBitcoinError> {
    let mut wallet_guard = wallet.write().await;
    let wallet = wallet_guard
        .as_mut()
        .ok_or_else(|| CoreBitcoinError::WalletNotAvailable)?;

    let address = wallet.get_invoice_address(&invoice_id)?;

    Ok(Json(InvoiceAddressResponse {
        invoice_id,
        address,
    }))
}

/// GET /api/bitcoin/confirmations/:invoice_id
///
/// Check payment confirmations for an invoice.
/// Returns whether payment is made and confirmed with required confirmations.
pub async fn check_payment_confirmation(
    State(wallet): State<SharedBitcoinWallet>,
    Path(invoice_id): Path<String>,
) -> Result<Json<PaymentConfirmationResponse>, CoreBitcoinError> {
    let wallet_guard = wallet.read().await;
    let wallet = wallet_guard
        .as_ref()
        .ok_or_else(|| CoreBitcoinError::WalletNotAvailable)?;

    let status = wallet.check_payment_confirmation(&invoice_id)?;

    Ok(Json(PaymentConfirmationResponse {
        invoice_id,
        is_paid: status.is_paid,
        is_confirmed: status.is_confirmed,
        confirmations: status.confirmations,
        address: status.address,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_invoice_address_response_serialization() {
        let response = InvoiceAddressResponse {
            invoice_id: "inv_123".to_string(),
            address: "tb1qtestaddress".to_string(),
        };
        let json = serde_json::to_string(&response).unwrap();
        assert!(json.contains("invoice_id"));
        assert!(json.contains("address"));
    }

    #[test]
    fn test_payment_confirmation_response_serialization() {
        let response = PaymentConfirmationResponse {
            invoice_id: "inv_123".to_string(),
            is_paid: true,
            is_confirmed: true,
            confirmations: 6,
            address: "tb1qtestaddress".to_string(),
        };
        let json = serde_json::to_string(&response).unwrap();
        assert!(json.contains("is_paid"));
        assert!(json.contains("is_confirmed"));
        assert!(json.contains("confirmations"));
    }
}
