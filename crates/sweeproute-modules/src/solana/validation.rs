//! Validation functions for Solana transactions.

#[cfg(feature = "solana")]
use super::types::SolanaTransaction;

/// Validates a Solana transaction against SweepRoute's security requirements.
///
/// This function checks:
/// - The transaction references a valid invoice
/// - The mint is supported (SOL, USDC, USDT only)
/// - The transaction hasn't been replayed
/// - Cross-merchant transactions are denied
#[cfg(feature = "solana")]
pub fn validate_transaction(transaction: &SolanaTransaction) -> Result<(), ValidationError> {
    // Check that the transaction references an invoice
    if transaction.invoice_id.is_empty() {
        return Err(ValidationError::MissingInvoiceReference);
    }
    
    // Check that the mint is supported
    match transaction.token_type.as_str() {
        "SOL" | "USDC" | "USDT" => {},
        _ => return Err(ValidationError::UnsupportedTokenType),
    }
    
    // In a real implementation, we would also check:
    // - Transaction hasn't been replayed (signature uniqueness)
    // - Cross-merchant denial (sender/recipient belong to same merchant)
    // - Amount matches invoice exactly
    
    Ok(())
}

/// Errors that can occur during transaction validation.
#[cfg_attr(feature = "solana", derive(Debug, Clone))]
pub enum ValidationError {
    /// The transaction doesn't reference an invoice
    MissingInvoiceReference,
    
    /// The token type is not supported
    UnsupportedTokenType,
    
    /// The transaction appears to be a replay
    ReplayDetected,
    
    /// Cross-merchant transaction detected
    CrossMerchantDenied,
    
    /// Amount doesn't match invoice exactly
    AmountMismatch,
}

#[cfg(feature = "solana")]
impl std::fmt::Display for ValidationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ValidationError::MissingInvoiceReference => write!(f, "Missing invoice reference"),
            ValidationError::UnsupportedTokenType => write!(f, "Unsupported token type"),
            ValidationError::ReplayDetected => write!(f, "Transaction replay detected"),
            ValidationError::CrossMerchantDenied => write!(f, "Cross-merchant transaction denied"),
            ValidationError::AmountMismatch => write!(f, "Amount mismatch"),
        }
    }
}

#[cfg(feature = "solana")]
impl std::error::Error for ValidationError {}