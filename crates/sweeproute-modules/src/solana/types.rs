//! Type definitions for the Solana adapter module.

#[cfg(feature = "solana")]
use serde::{Deserialize, Serialize};
#[cfg(feature = "solana")]
use std::collections::HashMap;

/// Represents a Solana transaction in SweepRoute's system.
#[cfg_attr(feature = "solana", derive(Debug, Clone, serde::Serialize, serde::Deserialize))]
pub struct SolanaTransaction {
    /// The transaction signature/hash
    pub signature: String,
    
    /// The sender's public key
    pub sender: String,
    
    /// The recipient's public key
    pub recipient: String,
    
    /// The amount transferred
    pub amount: u64,
    
    /// The token type (SOL, USDC, USDT)
    pub token_type: String,
    
    /// Reference to the associated invoice
    pub invoice_id: String,
    
    /// Timestamp of the transaction
    pub timestamp: u64,
    
    /// Confirmation status
    pub confirmed: bool,
    
    /// Block height at which the transaction was confirmed
    pub slot: Option<u64>,
}

/// Represents a payment request to be processed on Solana.
#[cfg_attr(feature = "solana", derive(Debug, Clone, serde::Serialize, serde::Deserialize))]
pub struct PaymentRequest {
    /// The invoice ID this payment is for
    pub invoice_id: String,
    
    /// The amount to transfer
    pub amount: u64,
    
    /// The recipient's Solana address
    pub recipient: String,
    
    /// The token type to use (SOL, USDC, USDT)
    pub token_type: String,
    
    /// Optional memo/note for the transaction
    pub memo: Option<String>,
}

/// Response from processing a payment.
#[cfg_attr(feature = "solana", derive(Debug, Clone, serde::Serialize, serde::Deserialize))]
pub struct PaymentResponse {
    /// The transaction signature
    pub signature: String,
    
    /// Whether the transaction was successful
    pub success: bool,
    
    /// Error message if the transaction failed
    pub error: Option<String>,
    
    /// Confirmation status
    pub confirmed: bool,
}

/// Configuration for the Solana adapter.
#[cfg_attr(feature = "solana", derive(Debug, Clone, serde::Serialize, serde::Deserialize))]
pub struct SolanaConfig {
    /// The Solana cluster to connect to (devnet only in this implementation)
    pub cluster_url: String,
    
    /// The payer's keypair path (secure storage location)
    pub payer_keypair_path: String,
    
    /// Mapping of token names to their mint addresses
    pub token_mints: std::collections::HashMap<String, String>,
    
    /// Minimum confirmation depth required
    pub confirmation_depth: u64,
    
    /// Timeout for transaction confirmation
    pub confirmation_timeout: u64,
}