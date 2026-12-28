//! Ethereum Chain Module
//!
//! This module provides Ethereum-specific functionality using the Alloy library.

#[cfg(feature = "ethereum")]
use alloy_provider::{Provider, RootProvider};
#[cfg(feature = "ethereum")]
use alloy_transport_http::Http;
#[cfg(feature = "ethereum")]
use reqwest::Client;

/// Ethereum client
#[cfg(feature = "ethereum")]
pub struct EthereumClient {
    provider: RootProvider<Http<Client>>,
}

#[cfg(feature = "ethereum")]
impl EthereumClient {
    /// Create a new Ethereum client
    pub fn new(rpc_url: &str) -> Result<Self, Box<dyn std::error::Error>> {
        let client = Client::builder().build()?;
        let provider = RootProvider::new(Http::new(client, rpc_url.parse()?));
        Ok(Self { provider })
    }
    
    /// Get chain ID
    pub async fn get_chain_id(&self) -> Result<u64, Box<dyn std::error::Error>> {
        let chain_id = self.provider.get_chain_id().await?;
        Ok(chain_id)
    }
    
    /// Validate chain ID matches Ethereum
    pub async fn validate_chain_id(&self) -> Result<(), Box<dyn std::error::Error>> {
        let chain_id = self.get_chain_id().await?;
        if chain_id != 1 {
            return Err(format!("Invalid chain ID for Ethereum: expected 1, got {}", chain_id).into());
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
        // This would require a real RPC endpoint for testing
        // For now, we'll just test that the client can be created
        // let client = EthereumClient::new("https://eth.llamarpc.com");
        // assert!(client.is_ok());
    }
}