//! Solana adapter module for SweepRoute Foundation.
//!
//! This module provides integration with the Solana blockchain for processing
//! payments in SOL and SPL tokens (USDC/USDT). It enforces strict security
//! measures including reference/memo binding to invoices, confirmation policies,
//! and cross-merchant denial.
//!
//! All operations are limited to devnet/testnet environments only, with no
//! support for mainnet or live money transactions.

#[cfg(feature = "solana")]
mod client;
#[cfg(feature = "solana")]
mod processor;
#[cfg(feature = "solana")]
mod types;
#[cfg(feature = "solana")]
mod validation;

#[cfg(feature = "solana")]
pub use client::SolanaClient;
#[cfg(feature = "solana")]
pub use processor::SolanaProcessor;
#[cfg(feature = "solana")]
pub use types::*;
#[cfg(feature = "solana")]
pub use validation::validate_transaction;

/// Initialize the Solana module.
///
/// This function should be called during application startup to initialize
/// the Solana client and verify connectivity to the network.
#[cfg(feature = "solana")]
pub fn init() -> Result<(), Box<dyn std::error::Error>> {
    // Initialize the Solana client
    let _client = SolanaClient::new()?;
    
    // Verify connectivity to devnet
    // This will be implemented with proper error handling
    
    Ok(())
}

/// Process a payment through the Solana network.
///
/// This function handles the complete payment flow including:
/// - Validating the invoice reference
/// - Checking mint compatibility (SOL, USDC, USDT only)
/// - Submitting the transaction
/// - Confirming the transaction
/// - Recording the transaction details
#[cfg(feature = "solana")]
pub fn process_payment(
    invoice_id: &str,
    amount: u64,
    recipient: &str,
    token_type: &str,
) -> Result<String, Box<dyn std::error::Error>> {
    // Validate inputs
    if invoice_id.is_empty() || recipient.is_empty() || token_type.is_empty() {
        return Err("Invalid payment parameters".into());
    }
    
    // Validate token type (only SOL, USDC, USDT allowed)
    match token_type {
        "SOL" | "USDC" | "USDT" => {},
        _ => return Err("Unsupported token type".into()),
    }
    
    // Process the payment
    let tx_signature = SolanaProcessor::process_payment(invoice_id, amount, recipient, token_type)?;
    
    Ok(tx_signature)
}