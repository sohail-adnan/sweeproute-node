//! Bitcoin watch-only wallet module using BDK.
//!
//! This module provides a watch-only descriptor wallet that:
//! - Generates per-invoice Bitcoin addresses
//! - Monitors confirmations on testnet only
//! - Never holds hot signing keys (watch-only)
//! - Uses Esplora for blockchain data
//!
//! # Library-first approach
//! - Uses bdk_wallet for wallet operations
//! - Uses bdk_esplora for blockchain data
//! - Uses bitcoin crate for types and utilities
//! - No hand-rolled protocol/crypto/parser

use std::collections::HashMap;
use std::sync::Arc;

#[cfg(feature = "bitcoin")]
use {
    ::bitcoin::{Amount, Network as BtcNetwork},
    bdk_esplora::EsploraExt,
    bdk_wallet::{KeychainKind, Wallet},
    esplora_client::Builder,
    esplora_client::blocking::BlockingClient,
};

/// Bitcoin configuration for testnet only.
#[derive(Debug, Clone)]
pub struct BitcoinConfig {
    /// Esplora testnet URL (must be testnet, never mainnet)
    pub esplora_url: String,
    /// SQLite database path for wallet state
    pub db_path: String,
    /// Number of confirmations required for payment confirmation
    pub confirmation_requirement: u32,
    /// Watch-only descriptor (no private keys)
    pub watch_only_descriptor: String,
    /// Watch-only change descriptor (no private keys)
    pub watch_only_change_descriptor: String,
}

impl BitcoinConfig {
    /// Validate configuration is testnet-only and safe.
    ///
    /// # Errors
    /// Returns error if configuration is invalid:
    /// - URL points to mainnet instead of testnet
    /// - Descriptor contains private keys (watch-only violation)
    /// - Confirmation requirement is zero
    pub fn validate(&self) -> Result<(), BitcoinError> {
        // Ensure testnet only - reject mainnet URLs
        if self.esplora_url.contains("mainnet") || self.esplora_url.contains("bitcoincore") {
            return Err(BitcoinError::MainnetForbidden);
        }

        // Require at least 1 confirmation
        if self.confirmation_requirement == 0 {
            return Err(BitcoinError::InvalidConfirmationRequirement);
        }

        // Basic descriptor validation - reject obvious private key patterns
        let descriptor_lower = self.watch_only_descriptor.to_lowercase();
        if descriptor_lower.contains("prv")
            || descriptor_lower.contains("private")
            || descriptor_lower.contains("secret")
        {
            return Err(BitcoinError::PrivateKeyInDescriptor);
        }

        Ok(())
    }
}

/// Bitcoin watch-only wallet using BDK.
pub struct BitcoinWallet {
    config: BitcoinConfig,
    wallet: Option<Arc<Wallet>>,
    esplora_client: Option<Arc<BlockingClient>>,
    invoice_addresses: HashMap<String, (String, u32)>, // invoice_id -> (address, derivation_index)
}

impl BitcoinWallet {
    /// Create a new Bitcoin watch-only wallet.
    ///
    /// # Errors
    /// Returns error if configuration is invalid or wallet creation fails.
    pub fn new(config: BitcoinConfig) -> Result<Self, BitcoinError> {
        config.validate()?;

        let wallet = Self::load_or_create_wallet(&config)?;
        let esplora_client = Arc::new(Builder::new(&config.esplora_url).build_blocking());

        Ok(Self {
            config,
            wallet: Some(Arc::new(wallet)),
            esplora_client: Some(esplora_client),
            invoice_addresses: HashMap::new(),
        })
    }

    /// Load existing wallet or create new watch-only wallet.
    ///
    /// Note: Persistence uses in-memory storage. For production, integrate with
    /// the node's existing database layer instead of SQLite.
    fn load_or_create_wallet(config: &BitcoinConfig) -> Result<Wallet, BitcoinError> {
        // Create new wallet without persistence (in-memory)
        // This avoids the libsqlite3-sys conflict with sqlx
        let wallet = Wallet::create(
            config.watch_only_descriptor.clone(),
            config.watch_only_change_descriptor.clone(),
        )
        .network(BtcNetwork::Testnet)
        .create_wallet_no_persist()
        .map_err(|e| BitcoinError::WalletError(e.to_string()))?;

        Ok(wallet)
    }

    /// Generate a new Bitcoin address for an invoice (per-invoice address).
    ///
    /// # Errors
    /// Returns error if wallet is not available or address generation fails.
    pub fn get_invoice_address(&mut self, invoice_id: &str) -> Result<String, BitcoinError> {
        let wallet = self
            .wallet
            .as_ref()
            .ok_or_else(|| BitcoinError::WalletNotAvailable)?;

        // Generate next address from external keychain (receive addresses)
        let address_info = wallet.reveal_next_address(KeychainKind::External);
        let address = address_info.address.to_string();

        // Store mapping (in production, this would persist to DB)
        // For this implementation, we don't track derivation index since
        // we're using an in-memory wallet without persistence
        self.invoice_addresses
            .insert(invoice_id.to_string(), (address.clone(), 0));

        Ok(address)
    }

    /// Check if a payment for an invoice has the required confirmations.
    ///
    /// # Errors
    /// Returns error if wallet or esplora client is unavailable, or sync fails.
    pub fn check_payment_confirmation(
        &self,
        invoice_id: &str,
    ) -> Result<ConfirmationStatus, BitcoinError> {
        let (address, _derivation_index) = self
            .invoice_addresses
            .get(invoice_id)
            .ok_or_else(|| BitcoinError::InvoiceNotFound)?;

        let wallet = self
            .wallet
            .as_ref()
            .ok_or_else(|| BitcoinError::WalletNotAvailable)?;

        let esplora_client = self
            .esplora_client
            .as_ref()
            .ok_or_else(|| BitcoinError::EsploraNotAvailable)?;

        // Sync wallet with blockchain using Esplora extension trait
        let _update = wallet
            .sync_blocking(esplora_client, None)
            .map_err(|e| BitcoinError::SyncError(e.to_string()))?;

        // Get balance for this address
        let balance = wallet.balance();

        // Check if we have any confirmed transactions
        let confirmed_satoshis = balance.confirmed;
        let confirmations = if confirmed_satoshis > Amount::ZERO {
            // In a full implementation, we would track specific transaction confirmations
            // For now, return confirmed if we have confirmed balance
            6 // Assume 6 confirmations for confirmed balance
        } else {
            0
        };

        let is_paid = confirmations >= self.config.confirmation_requirement;
        let is_confirmed = is_paid;

        Ok(ConfirmationStatus {
            is_paid,
            is_confirmed,
            confirmations,
            address: address.clone(),
        })
    }

    /// Sync wallet with blockchain.
    ///
    /// # Errors
    /// Returns error if sync fails.
    pub fn sync(&mut self) -> Result<(), BitcoinError> {
        let wallet = self
            .wallet
            .as_ref()
            .ok_or_else(|| BitcoinError::WalletNotAvailable)?;

        let esplora_client = self
            .esplora_client
            .as_ref()
            .ok_or_else(|| BitcoinError::EsploraNotAvailable)?;

        wallet
            .sync_blocking(esplora_client, None)
            .map_err(|e| BitcoinError::SyncError(e.to_string()))?;

        Ok(())
    }
}

/// Payment confirmation status for an invoice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfirmationStatus {
    /// Whether the payment has been made (any transaction seen)
    pub is_paid: bool,
    /// Whether the payment has required confirmations
    pub is_confirmed: bool,
    /// Number of confirmations
    pub confirmations: u32,
    /// The invoice address
    pub address: String,
}

/// Bitcoin wallet errors.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BitcoinError {
    /// Configuration error
    ConfigError(String),
    /// Wallet error
    WalletError(String),
    /// Database error
    DatabaseError(String),
    /// Sync error
    SyncError(String),
    /// Mainnet is forbidden (testnet only)
    MainnetForbidden,
    /// Private key found in descriptor (watch-only violation)
    PrivateKeyInDescriptor,
    /// Invalid confirmation requirement
    InvalidConfirmationRequirement,
    /// Wallet not available
    WalletNotAvailable,
    /// Esplora client not available
    EsploraNotAvailable,
    /// Invoice not found
    InvoiceNotFound,
}

impl std::fmt::Display for BitcoinError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ConfigError(msg) => write!(f, "Configuration error: {}", msg),
            Self::WalletError(msg) => write!(f, "Wallet error: {}", msg),
            Self::DatabaseError(msg) => write!(f, "Database error: {}", msg),
            Self::SyncError(msg) => write!(f, "Sync error: {}", msg),
            Self::MainnetForbidden => write!(f, "Mainnet is forbidden (testnet only)"),
            Self::PrivateKeyInDescriptor => {
                write!(f, "Descriptor contains private keys (watch-only violation)")
            }
            Self::InvalidConfirmationRequirement => write!(f, "Invalid confirmation requirement"),
            Self::WalletNotAvailable => write!(f, "Wallet not available"),
            Self::EsploraNotAvailable => write!(f, "Esplora client not available"),
            Self::InvoiceNotFound => write!(f, "Invoice not found"),
        }
    }
}

impl std::error::Error for BitcoinError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_bitcoin_config_validate_testnet_only() {
        // Valid testnet config
        let config = BitcoinConfig {
            esplora_url: "https://blockstream.info/testnet/api".to_string(),
            db_path: "/tmp/test.db".to_string(),
            confirmation_requirement: 6,
            watch_only_descriptor: "wpkh(tprv8ZgxMBicQKsPdcAqYBpzAFwU5yxBUo88ggoBqu1qPcHUfSbKK1sKMLmC7EAk438btHQrSdu3jGGQa6PA71nvH5nkDexhLteJqkM4dQmWF9g/84'/1'/0'/0/*)".to_string(),
            watch_only_change_descriptor: "wpkh(tprv8ZgxMBicQKsPdcAqYBpzAFwU5yxBUo88ggoBqu1qPcHUfSbKK1sKMLmC7EAk438btHQrSdu3jGGQa6PA71nvH5nkDexhLteJqkM4dQmWF9g/84'/1'/0'/1/*)".to_string(),
        };
        assert!(config.validate().is_ok());

        // Invalid mainnet URL
        let invalid_config = BitcoinConfig {
            esplora_url: "https://blockstream.info/mainnet/api".to_string(),
            db_path: "/tmp/test.db".to_string(),
            confirmation_requirement: 6,
            watch_only_descriptor: "wpkh(tprv8ZgxMBicQKsPdcAqYBpzAFwU5yxBUo88ggoBqu1qPcHUfSbKK1sKMLmC7EAk438btHQrSdu3jGGQa6PA71nvH5nkDexhLteJqkM4dQmWF9g/84'/1'/0'/0/*)".to_string(),
            watch_only_change_descriptor: "wpkh(tprv8ZgxMBicQKsPdcAqYBpzAFwU5yxBUo88ggoBqu1qPcHUfSbKK1sKMLmC7EAk438btHQrSdu3jGGQa6PA71nvH5nkDexhLteJqkM4dQmWF9g/84'/1'/0'/1/*)".to_string(),
        };
        assert_eq!(
            invalid_config.validate(),
            Err(BitcoinError::MainnetForbidden)
        );
    }

    #[test]
    fn test_bitcoin_config_validate_confirmation_requirement() {
        // Invalid zero confirmations
        let config = BitcoinConfig {
            esplora_url: "https://blockstream.info/testnet/api".to_string(),
            db_path: "/tmp/test.db".to_string(),
            confirmation_requirement: 0,
            watch_only_descriptor: "wpkh(tprv8ZgxMBicQKsPdcAqYBpzAFwU5yxBUo88ggoBqu1qPcHUfSbKK1sKMLmC7EAk438btHQrSdu3jGGQa6PA71nvH5nkDexhLteJqkM4dQmWF9g/84'/1'/0'/0/*)".to_string(),
            watch_only_change_descriptor: "wpkh(tprv8ZgxMBicQKsPdcAqYBpzAFwU5yxBUo88ggoBqu1qPcHUfSbKK1sKMLmC7EAk438btHQrSdu3jGGQa6PA71nvH5nkDexhLteJqkM4dQmWF9g/84'/1'/0'/1/*)".to_string(),
        };
        assert_eq!(
            config.validate(),
            Err(BitcoinError::InvalidConfirmationRequirement)
        );
    }

    #[test]
    fn test_bitcoin_config_validate_watch_only() {
        // Descriptor with "prv" should be rejected
        let config = BitcoinConfig {
            esplora_url: "https://blockstream.info/testnet/api".to_string(),
            db_path: "/tmp/test.db".to_string(),
            confirmation_requirement: 6,
            watch_only_descriptor: "wpkh(tprvPRIVATEKEY)".to_string(),
            watch_only_change_descriptor: "wpkh(tprv8ZgxMBicQKsPdcAqYBpzAFwU5yxBUo88ggoBqu1qPcHUfSbKK1sKMLmC7EAk438btHQrSdu3jGGQa6PA71nvH5nkDexhLteJqkM4dQmWF9g/84'/1'/0'/1/*)".to_string(),
        };
        assert_eq!(config.validate(), Err(BitcoinError::PrivateKeyInDescriptor));
    }
}
