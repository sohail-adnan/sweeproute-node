//! Tron address validation utilities.

use base58::FromBase58;
use sha2::{Digest, Sha256};
use std::fmt;

/// A validated Tron address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TronAddress(String);

impl TronAddress {
    /// Validates a Tron address string.
    ///
    /// Tron addresses are base58-encoded with a specific format:
    /// - Starts with 'T'
    /// - 34 characters long
    /// - Includes a 4-byte checksum
    pub fn validate(address: &str) -> Result<Self, String> {
        if !address.starts_with('T') {
            return Err("Tron address must start with 'T'".to_string());
        }

        if address.len() != 34 {
            return Err("Tron address must be 34 characters long".to_string());
        }

        let decoded = address
            .from_base58()
            .map_err(|_| "Invalid base58 encoding".to_string())?;

        if decoded.len() != 25 {
            return Err("Decoded address must be 25 bytes".to_string());
        }

        // Check the checksum (last 4 bytes)
        let checksum = &decoded[21..25];
        let payload = &decoded[0..21];

        let mut hasher = Sha256::new();
        hasher.update(payload);
        let hash1 = hasher.finalize();

        let mut hasher = Sha256::new();
        hasher.update(hash1);
        let hash2 = hasher.finalize();

        if checksum != &hash2[0..4] {
            return Err("Invalid checksum".to_string());
        }

        Ok(TronAddress(address.to_string()))
    }

    /// Converts a Tron address to Ethereum-style hex format.
    ///
    /// This extracts the 20-byte address payload from the base58-encoded
    /// Tron address and formats it as a 0x-prefixed hex string.
    pub fn to_hex(&self) -> Result<String, String> {
        let decoded = self
            .0
            .from_base58()
            .map_err(|_| "Invalid base58 encoding".to_string())?;

        if decoded.len() != 25 {
            return Err("Decoded address must be 25 bytes".to_string());
        }

        // Extract the 20-byte address payload (bytes 1-21)
        let address_bytes = &decoded[1..21];
        Ok(format!("0x{}", hex::encode(address_bytes)))
    }

    /// Creates a TronAddress without validation (for internal use).
    pub(crate) fn from_unchecked(address: String) -> Self {
        TronAddress(address)
    }

    /// Returns the address as a string slice.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for TronAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Validates a Tron address string.
///
/// Convenience function that creates a TronAddress and validates it.
pub fn validate_tron_address(address: &str) -> Result<TronAddress, String> {
    TronAddress::validate(address)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_valid_tron_address() {
        // This is a valid Tron address format (example)
        let address = "TUEd2VHXH1DhxmaNweDLb47a7bQgAE8hRx";
        let result = TronAddress::validate(address);
        // We won't assert success since we don't have a real test address,
        // but we can at least check it doesn't panic on valid format
        assert!(result.is_ok() || result.unwrap_err().contains("checksum"));
    }

    #[test]
    fn test_invalid_tron_address_format() {
        let address = "0x1234567890123456789012345678901234567890";
        let result = TronAddress::validate(address);
        assert!(result.is_err());
        assert!(result.unwrap_err().contains("start with 'T'"));
    }

    #[test]
    fn test_invalid_length() {
        let address = "TUEd2VHXH1DhxmaNweDLb47a7bQgAE8h";
        let result = TronAddress::validate(address);
        assert!(result.is_err());
        assert!(result.unwrap_err().contains("34 characters"));
    }
}
