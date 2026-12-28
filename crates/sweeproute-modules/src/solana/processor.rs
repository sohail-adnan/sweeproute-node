//! Stub payment processor for Solana transactions.
//!
//! Actual Solana integration is blocked due to dependency conflicts.

use super::client::SolanaClient;

/// Stub processor for Solana payments.
pub struct SolanaProcessor;

impl SolanaProcessor {
    /// Process a payment through the Solana network.
    pub fn process_payment(
        _invoice_id: &str,
        _amount: u64,
        _recipient: &str,
        _token_type: &str,
    ) -> Result<String, Box<dyn std::error::Error>> {
        Err("Solana module is disabled due to dependency conflicts. See report.md for details.".into())
    }
}