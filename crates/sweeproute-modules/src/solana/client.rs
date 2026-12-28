//! Minimal Solana client stub.
//!
//! Actual Solana integration is blocked due to dependency conflicts:
//! - curve25519-dalek v3.2.1 (via solana-sdk) requires zeroize >=1, <1.4
//! - ed25519-dalek v3.0.0 (via sweeproute-core) requires zeroize ^1.5
//! These requirements are incompatible.

/// Stub Solana client structure.
pub struct SolanaClient;

impl SolanaClient {
    /// Create a new Solana client instance.
    pub fn new() -> Result<Self, Box<dyn std::error::Error>> {
        Err("Solana module is disabled due to dependency conflicts. See report.md for details.".into())
    }

    /// Get the client's wallet address.
    pub fn get_wallet_address(&self) -> String {
        "".to_string()
    }

    /// Check if a mint is valid for SweepRoute.
    pub fn is_valid_mint(&self, _mint: &str) -> bool {
        false
    }
}