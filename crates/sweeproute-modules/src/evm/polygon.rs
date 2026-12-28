//! Polygon Chain Module
//!
//! This module provides Polygon-specific functionality using the Alloy library.

#[cfg(feature = "polygon")]
use alloy_provider::{Provider, RootProvider};
#[cfg(feature = "polygon")]
use alloy_transport_http::Http;
#[cfg(feature = "polygon")]
use reqwest::Client;

/// Polygon client
#[cfg(feature = "polygon")]
pub struct PolygonClient {
    provider: RootProvider<Http<Client>>,
}

#[cfg(feature = "polygon")]
impl PolygonClient {
    /// Create a new Polygon client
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
    
    /// Validate chain ID matches Polygon
    pub async fn validate_chain_id(&self) -> Result<(), Box<dyn std::error::Error>> {
        let chain_id = self.get_chain_id().await?;
        if chain_id != 137 {
            return Err(format!("Invalid chain ID for Polygon: expected 137, got {}", chain_id).into());
        }
        Ok(())
    }
}