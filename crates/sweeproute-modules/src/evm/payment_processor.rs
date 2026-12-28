//! Payment Processor Module
//!
//! This module handles payment processing using the Alloy library.
//! It provides functionality for validating transactions and processing payments.

use super::chain_registry::{Chain, ChainRegistry};
use super::token_registry::{Token, TokenRegistry, TokenDecimalsError};
use std::collections::HashMap;

/// Payment request
#[derive(Debug, Clone)]
pub struct PaymentRequest {
    pub chain: Chain,
    pub token: Token,
    pub amount: String,
    pub recipient: String,
    pub sender: String,
}

/// Payment result
#[derive(Debug, Clone)]
pub struct PaymentResult {
    pub transaction_hash: String,
    pub status: PaymentStatus,
    pub confirmation_required: bool,
}

/// Payment status
#[derive(Debug, Clone, PartialEq)]
pub enum PaymentStatus {
    Success,
    Pending,
    Failed,
}

/// Error type for payment processing
#[derive(Debug, thiserror::Error)]
pub enum PaymentError {
    #[error("Chain ID validation failed: {0}")]
    ChainIdValidation(#[from] super::chain_registry::ChainIdError),
    #[error("Token decimals validation failed: {0}")]
    TokenDecimalsValidation(#[from] TokenDecimalsError),
    #[error("Invalid recipient address: {address}")]
    InvalidRecipientAddress { address: String },
    #[error("Invalid sender address: {address}")]
    InvalidSenderAddress { address: String },
    #[error("Chain not supported: {chain}")]
    ChainNotSupported { chain: String },
    #[error("Token not supported: {token}")]
    TokenNotSupported { token: String },
    #[error("RPC endpoint disagreement detected")]
    RpcDisagreement,
    #[error("Insufficient funds")]
    InsufficientFunds,
}

/// Payment processor that handles payment operations
pub struct PaymentProcessor {
    chain_registry: ChainRegistry,
    token_registry: TokenRegistry,
    rpc_results: HashMap<String, Vec<bool>>,
}

impl PaymentProcessor {
    /// Create a new payment processor
    pub fn new() -> Self {
        Self {
            chain_registry: ChainRegistry::new(),
            token_registry: TokenRegistry::new(),
            rpc_results: HashMap::new(),
        }
    }
    
    /// Process a payment
    pub fn process_payment(&mut self, request: PaymentRequest) -> Result<PaymentResult, PaymentError> {
        // Validate chain
        if !self.chain_registry.is_supported(&request.chain) {
            return Err(PaymentError::ChainNotSupported {
                chain: format!("{:?}", request.chain),
            });
        }
        
        // Validate token
        if !self.token_registry.is_supported(&request.token) {
            return Err(PaymentError::TokenNotSupported {
                token: format!("{:?}", request.token),
            });
        }
        
        // Validate recipient address format (simplified validation)
        if !request.recipient.starts_with("0x") || request.recipient.len() != 42 {
            return Err(PaymentError::InvalidRecipientAddress {
                address: request.recipient,
            });
        }
        
        // Validate sender address format (simplified validation)
        if !request.sender.starts_with("0x") || request.sender.len() != 42 {
            return Err(PaymentError::InvalidSenderAddress {
                address: request.sender,
            });
        }
        
        // Validate token decimals
        request.token.validate_decimals(&request.amount)?;
        
        // Simulate RPC agreement check (in a real implementation, this would call actual RPC endpoints)
        let rpc_agreement = self.check_rpc_agreement(&request.chain);
        if !rpc_agreement {
            return Err(PaymentError::RpcDisagreement);
        }
        
        // Simulate payment processing
        let transaction_hash = format!("0x{}", hex::encode(rand::random::<[u8; 32]>()));
        
        Ok(PaymentResult {
            transaction_hash,
            status: PaymentStatus::Success,
            confirmation_required: true,
        })
    }
    
    /// Check RPC agreement between multiple endpoints
    fn check_rpc_agreement(&mut self, chain: &Chain) -> bool {
        // In a real implementation, this would call multiple RPC endpoints and compare results
        // For now, we'll simulate this behavior
        let chain_name = format!("{:?}", chain);
        let results = self.rpc_results.entry(chain_name).or_insert_with(|| vec![]);
        
        // Add a new "result" (true = agreement, false = disagreement)
        results.push(true);
        
        // For demonstration, we'll always return true
        // In a real implementation, this would depend on actual RPC calls
        true
    }
    
    /// Record RPC result for testing purposes
    #[cfg(test)]
    pub fn record_rpc_result(&mut self, chain: &Chain, result: bool) {
        let chain_name = format!("{:?}", chain);
        let results = self.rpc_results.entry(chain_name).or_insert_with(|| vec![]);
        results.push(result);
    }
}

impl Default for PaymentProcessor {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::Rng;

    #[test]
    fn test_payment_processing() {
        let mut processor = PaymentProcessor::new();
        
        let request = PaymentRequest {
            chain: Chain::Ethereum,
            token: Token::Usdc,
            amount: "100.0".to_string(),
            recipient: "0x742d35Cc6634C0532925a3b8D4C0532925a3b8D4".to_string(),
            sender: "0x742d35Cc6634C0532925a3b8D4C0532925a3b8D5".to_string(),
        };
        
        let result = processor.process_payment(request);
        assert!(result.is_ok());
        
        let result = result.unwrap();
        assert_eq!(result.status, PaymentStatus::Success);
        assert!(result.transaction_hash.starts_with("0x"));
        assert_eq!(result.confirmation_required, true);
    }
    
    #[test]
    fn test_payment_validation_errors() {
        let mut processor = PaymentProcessor::new();
        
        // Test invalid recipient address
        let request = PaymentRequest {
            chain: Chain::Ethereum,
            token: Token::Usdc,
            amount: "100.0".to_string(),
            recipient: "invalid_address".to_string(),
            sender: "0x742d35Cc6634C0532925a3b8D4C0532925a3b8D5".to_string(),
        };
        
        let result = processor.process_payment(request);
        assert!(matches!(result, Err(PaymentError::InvalidRecipientAddress { .. })));
        
        // Test invalid sender address
        let request = PaymentRequest {
            chain: Chain::Ethereum,
            token: Token::Usdc,
            amount: "100.0".to_string(),
            recipient: "0x742d35Cc6634C0532925a3b8D4C0532925a3b8D4".to_string(),
            sender: "invalid_address".to_string(),
        };
        
        let result = processor.process_payment(request);
        assert!(matches!(result, Err(PaymentError::InvalidSenderAddress { .. })));
        
        // Test token decimals validation
        let request = PaymentRequest {
            chain: Chain::Ethereum,
            token: Token::Usdc,
            amount: "100.1234567".to_string(), // 7 decimals, but USDC only supports 6
            recipient: "0x742d35Cc6634C0532925a3b8D4C0532925a3b8D4".to_string(),
            sender: "0x742d35Cc6634C0532925a3b8D4C0532925a3b8D5".to_string(),
        };
        
        let result = processor.process_payment(request);
        assert!(matches!(result, Err(PaymentError::TokenDecimalsValidation(_))));
    }
    
    #[test]
    fn test_unsupported_chain() {
        let mut processor = PaymentProcessor::new();
        
        // Temporarily disable Ethereum feature to test unsupported chain
        #[cfg(not(feature = "ethereum"))]
        {
            let request = PaymentRequest {
                chain: Chain::Ethereum,
                token: Token::Usdc,
                amount: "100.0".to_string(),
                recipient: "0x742d35Cc6634C0532925a3b8D4C0532925a3b8D4".to_string(),
                sender: "0x742d35Cc6634C0532925a3b8D4C0532925a3b8D5".to_string(),
            };
            
            let result = processor.process_payment(request);
            assert!(matches!(result, Err(PaymentError::ChainNotSupported { .. })));
        }
    }
}