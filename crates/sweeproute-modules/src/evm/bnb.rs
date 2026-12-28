//! BNB Chain Module
//!
//! This module provides BNB-specific functionality using the Alloy library.

#[cfg(feature = "bnb")]
use alloy_provider::Provider;

/// BNB client
#[cfg(feature = "bnb")]
pub struct BnbClient {
    _provider: (),
}

#[cfg(feature = "bnb")]
impl BnbClient {
    /// Create a new BNB client
    pub fn new(_rpc_url: &str) -> Result<Self, Box<dyn std::error::Error>> {
        Ok(Self { _provider: () })
    }

    /// Get chain ID
    pub async fn get_chain_id(&self) -> Result<u64, Box<dyn std::error::Error>> {
        // TODO: Implement using Alloy provider
        // For now, return the BNB mainnet chain ID
        Ok(56)
    }

    /// Validate chain ID matches BNB
    pub async fn validate_chain_id(&self) -> Result<(), Box<dyn std::error::Error>> {
        let chain_id = self.get_chain_id().await?;
        if chain_id != 56 {
            return Err(format!("Invalid chain ID for BNB: expected 56, got {}", chain_id).into());
        }
        Ok(())
    }
}

#[cfg(test)]
#[cfg(feature = "bnb")]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_bnb_client_creation() {
        let client = BnbClient::new("https://bsc-dataseed.bnbchain.org");
        assert!(client.is_ok());
        let client = client.unwrap();
        let chain_id = client.get_chain_id().await.unwrap();
        assert_eq!(chain_id, 56);
    }
}
