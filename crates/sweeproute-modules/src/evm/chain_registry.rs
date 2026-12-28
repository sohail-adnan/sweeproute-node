//! Chain Registry Module
//!
//! This module provides chain identification and validation functionality.
//! It ensures that only supported chains are used and validates chain IDs.

use std::collections::HashMap;

/// Supported EVM chains
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Chain {
    Ethereum,
    Polygon,
    Bnb,
}

/// Chain information including chain ID and RPC endpoints
#[derive(Debug, Clone)]
pub struct ChainInfo {
    pub chain_id: u64,
    pub rpc_endpoints: Vec<String>,
    pub name: &'static str,
}

impl Chain {
    /// Get chain information
    pub fn info(&self) -> ChainInfo {
        match self {
            Chain::Ethereum => ChainInfo {
                chain_id: 1,
                rpc_endpoints: vec![
                    "https://eth.llamarpc.com".to_string(),
                    "https://ethereum.publicnode.com".to_string(),
                ],
                name: "Ethereum",
            },
            Chain::Polygon => ChainInfo {
                chain_id: 137,
                rpc_endpoints: vec![
                    "https://polygon.llamarpc.com".to_string(),
                    "https://polygon-bor.publicnode.com".to_string(),
                ],
                name: "Polygon",
            },
            Chain::Bnb => ChainInfo {
                chain_id: 56,
                rpc_endpoints: vec![
                    "https://bsc-dataseed.bnbchain.org".to_string(),
                    "https://bsc.publicnode.com".to_string(),
                ],
                name: "BNB Smart Chain",
            },
        }
    }

    /// Validate chain ID
    pub fn validate_chain_id(&self, provided_chain_id: u64) -> Result<(), ChainIdError> {
        let expected_chain_id = self.info().chain_id;
        if provided_chain_id != expected_chain_id {
            Err(ChainIdError::Mismatch {
                expected: expected_chain_id,
                provided: provided_chain_id,
            })
        } else {
            Ok(())
        }
    }
}

/// Error type for chain ID validation
#[derive(Debug, thiserror::Error)]
pub enum ChainIdError {
    #[error("Chain ID mismatch: expected {expected}, provided {provided}")]
    Mismatch { expected: u64, provided: u64 },
}

/// Chain registry that manages supported chains
pub struct ChainRegistry {
    chains: HashMap<Chain, ChainInfo>,
}

impl ChainRegistry {
    /// Create a new chain registry
    pub fn new() -> Self {
        let mut registry = HashMap::new();
        
        // Only register chains that are enabled by features
        #[cfg(feature = "ethereum")]
        {
            let chain = Chain::Ethereum;
            registry.insert(chain.clone(), chain.info());
        }
        
        #[cfg(feature = "polygon")]
        {
            let chain = Chain::Polygon;
            registry.insert(chain.clone(), chain.info());
        }
        
        #[cfg(feature = "bnb")]
        {
            let chain = Chain::Bnb;
            registry.insert(chain.clone(), chain.info());
        }
        
        Self { chains: registry }
    }
    
    /// Get chain information by chain enum
    pub fn get_chain_info(&self, chain: &Chain) -> Option<&ChainInfo> {
        self.chains.get(chain)
    }
    
    /// Check if a chain is supported
    pub fn is_supported(&self, chain: &Chain) -> bool {
        self.chains.contains_key(chain)
    }
    
    /// Get all supported chains
    pub fn supported_chains(&self) -> Vec<&Chain> {
        self.chains.keys().collect()
    }
}

impl Default for ChainRegistry {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_chain_info() {
        let ethereum = Chain::Ethereum;
        let info = ethereum.info();
        assert_eq!(info.chain_id, 1);
        assert_eq!(info.name, "Ethereum");
        assert!(!info.rpc_endpoints.is_empty());
        
        let polygon = Chain::Polygon;
        let info = polygon.info();
        assert_eq!(info.chain_id, 137);
        assert_eq!(info.name, "Polygon");
        assert!(!info.rpc_endpoints.is_empty());
        
        let bnb = Chain::Bnb;
        let info = bnb.info();
        assert_eq!(info.chain_id, 56);
        assert_eq!(info.name, "BNB Smart Chain");
        assert!(!info.rpc_endpoints.is_empty());
    }
    
    #[test]
    fn test_chain_id_validation() {
        let ethereum = Chain::Ethereum;
        assert!(ethereum.validate_chain_id(1).is_ok());
        assert!(ethereum.validate_chain_id(2).is_err());
        
        let polygon = Chain::Polygon;
        assert!(polygon.validate_chain_id(137).is_ok());
        assert!(polygon.validate_chain_id(1).is_err());
        
        let bnb = Chain::Bnb;
        assert!(bnb.validate_chain_id(56).is_ok());
        assert!(bnb.validate_chain_id(1).is_err());
    }
    
    #[test]
    fn test_chain_registry() {
        let registry = ChainRegistry::new();
        
        #[cfg(feature = "ethereum")]
        {
            assert!(registry.is_supported(&Chain::Ethereum));
            let info = registry.get_chain_info(&Chain::Ethereum).unwrap();
            assert_eq!(info.chain_id, 1);
        }
        
        #[cfg(feature = "polygon")]
        {
            assert!(registry.is_supported(&Chain::Polygon));
            let info = registry.get_chain_info(&Chain::Polygon).unwrap();
            assert_eq!(info.chain_id, 137);
        }
        
        #[cfg(feature = "bnb")]
        {
            assert!(registry.is_supported(&Chain::Bnb));
            let info = registry.get_chain_info(&Chain::Bnb).unwrap();
            assert_eq!(info.chain_id, 56);
        }
    }
}