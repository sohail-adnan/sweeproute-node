//! Solana client implementation for interacting with the Solana network.
//!
//! This module wraps the solana-client library to provide a simplified interface
//! for SweepRoute's specific needs, with built-in security checks and validation.

use solana_client::nonblocking::rpc_client::RpcClient;
use solana_sdk::{
    commitment_config::CommitmentConfig,
    pubkey::Pubkey,
    signature::{Keypair, Signature},
    transaction::Transaction,
};
use std::str::FromStr;

/// A wrapper around the Solana RPC client with SweepRoute-specific functionality.
pub struct SolanaClient {
    rpc_client: RpcClient,
    payer: Keypair,
}

impl SolanaClient {
    /// Create a new Solana client instance.
    ///
    /// Connects to the devnet cluster by default.
    pub fn new() -> Result<Self, Box<dyn std::error::Error>> {
        // Connect to devnet (testnet only)
        let rpc_url = "https://api.devnet.solana.com".to_string();
        let rpc_client = RpcClient::new_with_commitment(rpc_url, CommitmentConfig::confirmed());
        
        // In a real implementation, we would load the payer keypair from secure storage
        // For now, we'll generate a new keypair for testing purposes
        let payer = Keypair::new();
        
        Ok(Self {
            rpc_client,
            payer,
        })
    }
    
    /// Get the client's wallet address.
    pub fn get_wallet_address(&self) -> String {
        self.payer.pubkey().to_string()
    }
    
    /// Check if a mint is valid for SweepRoute (SOL, USDC, or USDT).
    pub fn is_valid_mint(&self, mint: &str) -> bool {
        // These are the devnet addresses for USDC and USDT
        // In production, we would use the mainnet addresses
        match mint {
            "So11111111111111111111111111111111111111112" => true, // SOL
            "Gh9ZwEmdLJ8DscKNTkTqPbNwLNNBjuSzaG9Vp2KGtKJr" => true, // Devnet USDC
            "5goWRao6a3yNC4dMZtvLiE5pMUxiFfyqYEiJAhX5Koq2" => true, // Devnet USDT
            _ => false,
        }
    }
    
    /// Submit a transaction to the Solana network.
    pub async fn submit_transaction(&self, transaction: &Transaction) -> Result<Signature, Box<dyn std::error::Error>> {
        let signature = self.rpc_client.send_transaction(transaction).await?;
        Ok(signature)
    }
    
    /// Confirm a transaction by signature.
    pub async fn confirm_transaction(&self, signature: &Signature) -> Result<bool, Box<dyn std::error::Error>> {
        let result = self.rpc_client.confirm_transaction(signature).await?;
        Ok(result)
    }
}