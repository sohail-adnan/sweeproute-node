//! Token Registry Module
//!
//! This module provides token information and validation functionality.
//! It ensures that only supported tokens are used and provides token decimals.
//! Token addresses are chain-specific to support multiple EVM chains.

use super::chain_registry::Chain;
use std::collections::HashMap;

/// Supported tokens
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Token {
    Usdc,
    Usdt,
    Pyusd,
    Cbbtc,
    Native,
}

impl Token {
    /// Get token symbol
    pub fn symbol(&self) -> &'static str {
        match self {
            Token::Usdc => "USDC",
            Token::Usdt => "USDT",
            Token::Pyusd => "PYUSD",
            Token::Cbbtc => "cbBTC",
            Token::Native => "NATIVE",
        }
    }

    /// Get token decimals
    pub fn decimals(&self) -> u8 {
        match self {
            Token::Usdc => 6,
            Token::Usdt => 6,
            Token::Pyusd => 6,
            Token::Cbbtc => 8,
            Token::Native => 18,
        }
    }

    /// Validate amount decimals match token decimals
    pub fn validate_decimals(&self, amount: &str) -> Result<(), TokenDecimalsError> {
        let decimals = self.decimals();
        if let Some(pos) = amount.find('.') {
            let decimal_places = amount.len() - pos - 1;
            if decimal_places > decimals as usize {
                return Err(TokenDecimalsError::TooManyDecimals {
                    token: self.symbol().to_string(),
                    max_decimals: decimals,
                    provided_decimals: decimal_places as u8,
                });
            }
        }
        Ok(())
    }
}

/// Error type for token decimals validation
#[derive(Debug, thiserror::Error)]
pub enum TokenDecimalsError {
    #[error(
        "Token {token} supports maximum {max_decimals} decimals, but {provided_decimals} were provided"
    )]
    TooManyDecimals {
        token: String,
        max_decimals: u8,
        provided_decimals: u8,
    },
}

/// Token information including contract addresses and decimals
#[derive(Debug, Clone)]
pub struct TokenInfo {
    pub symbol: &'static str,
    pub decimals: u8,
    pub contract_address: Option<&'static str>,
}

/// Token registry that manages supported tokens
pub struct TokenRegistry {
    tokens: HashMap<Token, TokenInfo>,
}

impl TokenRegistry {
    /// Create a new token registry
    pub fn new() -> Self {
        let mut registry = HashMap::new();

        // Register supported tokens with mainnet addresses
        // Note: In production, these should be per-chain addresses
        // For testnet-only implementation, using mainnet addresses as placeholders
        // BLOCKED: Need to implement per-chain address mapping when deploying to mainnet
        registry.insert(
            Token::Usdc,
            TokenInfo {
                symbol: "USDC",
                decimals: 6,
                contract_address: Some("0xA0b86991c6218b36c1d19D4a2e9Eb0cE3606eB48"),
            },
        );

        registry.insert(
            Token::Usdt,
            TokenInfo {
                symbol: "USDT",
                decimals: 6,
                contract_address: Some("0xdAC17F958D2ee523a2206206994597C13D831ec7"),
            },
        );

        registry.insert(
            Token::Pyusd,
            TokenInfo {
                symbol: "PYUSD",
                decimals: 6,
                contract_address: Some("0x6c3ea9036406852006290770BEdFcAbA0e23A0e8"),
            },
        );

        registry.insert(
            Token::Cbbtc,
            TokenInfo {
                symbol: "cbBTC",
                decimals: 8,
                contract_address: Some("0xcbB7C0000aB88B473b1f5aFd9ef808445Ed577f6"),
            },
        );

        registry.insert(
            Token::Native,
            TokenInfo {
                symbol: "NATIVE",
                decimals: 18,
                contract_address: None,
            },
        );

        Self { tokens: registry }
    }

    /// Get token information by token enum
    pub fn get_token_info(&self, token: &Token) -> Option<&TokenInfo> {
        self.tokens.get(token)
    }

    /// Check if a token is supported
    pub fn is_supported(&self, token: &Token) -> bool {
        self.tokens.contains_key(token)
    }

    /// Get all supported tokens
    pub fn supported_tokens(&self) -> Vec<&Token> {
        self.tokens.keys().collect()
    }

    /// Get token by symbol
    pub fn get_token_by_symbol(&self, symbol: &str) -> Option<&Token> {
        self.tokens
            .iter()
            .find(|(_, info)| info.symbol == symbol)
            .map(|(token, _)| token)
    }

    /// Get token contract address for a specific chain
    /// BLOCKED: Currently returns mainnet addresses for all chains
    /// TODO: Implement per-chain address mapping for production use
    pub fn get_token_address_for_chain(&self, token: &Token, _chain: &Chain) -> Option<&'static str> {
        self.get_token_info(token)?.contract_address
    }
}

impl Default for TokenRegistry {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_token_info() {
        let usdc = Token::Usdc;
        assert_eq!(usdc.symbol(), "USDC");
        assert_eq!(usdc.decimals(), 6);

        let usdt = Token::Usdt;
        assert_eq!(usdt.symbol(), "USDT");
        assert_eq!(usdt.decimals(), 6);

        let pyusd = Token::Pyusd;
        assert_eq!(pyusd.symbol(), "PYUSD");
        assert_eq!(pyusd.decimals(), 6);

        let cbbtc = Token::Cbbtc;
        assert_eq!(cbbtc.symbol(), "cbBTC");
        assert_eq!(cbbtc.decimals(), 8);

        let native = Token::Native;
        assert_eq!(native.symbol(), "NATIVE");
        assert_eq!(native.decimals(), 18);
    }

    #[test]
    fn test_token_decimals_validation() {
        let usdc = Token::Usdc;
        assert!(usdc.validate_decimals("100.123456").is_ok()); // 6 decimals
        assert!(usdc.validate_decimals("100.1234567").is_err()); // 7 decimals, too many

        let native = Token::Native;
        assert!(native.validate_decimals("1.123456789012345678").is_ok()); // 18 decimals
        assert!(native.validate_decimals("1.1234567890123456789").is_err()); // 19 decimals, too many
    }

    #[test]
    fn test_token_registry() {
        let registry = TokenRegistry::new();

        assert!(registry.is_supported(&Token::Usdc));
        assert!(registry.is_supported(&Token::Usdt));
        assert!(registry.is_supported(&Token::Pyusd));
        assert!(registry.is_supported(&Token::Cbbtc));
        assert!(registry.is_supported(&Token::Native));

        let usdc_info = registry.get_token_info(&Token::Usdc).unwrap();
        assert_eq!(usdc_info.symbol, "USDC");
        assert_eq!(usdc_info.decimals, 6);
        assert!(usdc_info.contract_address.is_some());

        let native_info = registry.get_token_info(&Token::Native).unwrap();
        assert_eq!(native_info.symbol, "NATIVE");
        assert_eq!(native_info.decimals, 18);
        assert!(native_info.contract_address.is_none());
    }

    #[test]
    fn test_get_token_by_symbol() {
        let registry = TokenRegistry::new();

        let token = registry.get_token_by_symbol("USDC");
        assert!(token.is_some());
        assert_eq!(token.unwrap(), &Token::Usdc);

        let token = registry.get_token_by_symbol("UNKNOWN");
        assert!(token.is_none());
    }
}
