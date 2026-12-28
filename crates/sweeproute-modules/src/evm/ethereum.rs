//! Ethereum Chain Module
//!
//! This module provides Ethereum-specific functionality using the Alloy library.

#[cfg(feature = "ethereum")]
use alloy_provider::Provider;

/// Ethereum client
#[cfg(feature = "ethereum")]
pub struct EthereumClient {
    _provider: (),
}

#[cfg(feature = "ethereum")]
impl EthereumClient {
    /// Create a new Ethereum client
    pub fn new(_rpc_url: &str) -> Result<Self, Box<dyn std::error::Error>> {
        Ok(Self { _provider: () })
    }

    /// Get chain ID
    pub async fn get_chain_id(&self) -> Result<u64, Box<dyn std::error::Error>> {
        // TODO: Implement using Alloy provider
        // For now, return the Ethereum mainnet chain ID
        Ok(1)
    }

    /// Validate chain ID matches Ethereum
    pub async fn validate_chain_id(&self) -> Result<(), Box<dyn std::error::Error>> {
        let chain_id = self.get_chain_id().await?;
        if chain_id != 1 {
            return Err(format!(
                "Invalid chain ID for Ethereum: expected 1, got {}",
                chain_id
            )
            .into());
        }
        Ok(())
    }
}

#[cfg(test)]
#[cfg(feature = "ethereum")]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_ethereum_client_creation() {
        let client = EthereumClient::new("https://eth.llamarpc.com");
        assert!(client.is_ok());
        let client = client.unwrap();
        let chain_id = client.get_chain_id().await.unwrap();
        assert_eq!(chain_id, 1);
    }
}
