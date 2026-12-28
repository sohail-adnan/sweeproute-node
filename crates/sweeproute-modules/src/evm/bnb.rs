//! BNB Chain Module
//!
//! This module provides BNB-specific functionality using the Alloy library.

#[cfg(feature = "bnb")]
use alloy_provider::{Provider, RootProvider};
#[cfg(feature = "bnb")]
use alloy_transport_http::Http;
#[cfg(feature = "bnb")]
use reqwest::Client;

/// BNB client
#[cfg(feature = "bnb")]
pub struct BnbClient {
    provider: RootProvider<Http<Client>>,
}

#[cfg(feature = "bnb")]
impl BnbClient {
    /// Create a new BNB client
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
    
    /// Validate chain ID matches BNB
    pub async fn validate_chain_id(&self) -> Result<(), Box<dyn std::error::Error>> {
        let chain_id = self.get_chain_id().await?;
        if chain_id != 56 {
            return Err(format!("Invalid chain ID for BNB: expected 56, got {}", chain_id).into());
        }
        Ok(())
    }
}