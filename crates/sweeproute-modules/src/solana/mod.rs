//! Solana adapter module stub for SweepRoute Foundation.
//!
//! NOTE: This module is a stub implementation only. Actual Solana integration
//! is blocked due to dependency version conflicts:
//! - curve25519-dalek v3.2.1 (via solana-sdk) requires zeroize >=1, <1.4
//! - ed25519-dalek v3.0.0 (via sweeproute-core) requires zeroize ^1.5
//! These requirements are incompatible and prevent compilation.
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
#[cfg(feature = "solana")]
pub fn init() -> Result<(), Box<dyn std::error::Error>> {
    Err("Solana module is disabled due to dependency conflicts. See report.md for details.".into())
}

/// Process a payment through the Solana network.
#[cfg(feature = "solana")]
pub fn process_payment(
    _invoice_id: &str,
    _amount: u64,
    _recipient: &str,
    _token_type: &str,
) -> Result<String, Box<dyn std::error::Error>> {
    Err("Solana module is disabled due to dependency conflicts. See report.md for details.".into())
}