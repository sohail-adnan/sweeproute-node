//! Tron TRC20 token transfer watcher utilities.

use crate::rpc::{parse_hex_u64, parse_hex_u128};
use serde_json::Value;

/// TRC20 Transfer event topic hash (same as ERC20)
pub const TRC20_TRANSFER_TOPIC: &str =
    "0xddf252ad1be2c89b69c2b068fc378daa952ba7f163c4a11628f55a4df523b3ef";

/// Parsed TRC20 transfer log event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TronTransferLog {
    pub token_address: String,
    pub to_address: String,
    pub amount: u128,
    pub tx_hash: String,
    pub log_index: i32,
    pub block_number: u64,
    pub removed: bool,
}

/// Parses a TRC20 transfer log from a JSON-RPC response.
///
/// Tron uses the same event signature as Ethereum for TRC20 transfers,
/// so the parsing logic is nearly identical to ERC20.
pub fn parse_trc20_transfer_log(log: &Value) -> Option<TronTransferLog> {
    let topics = log.get("topics")?.as_array()?;
    if topics.len() < 3 {
        return None;
    }

    // Check if this is a Transfer event
    if topics[0].as_str()?.to_lowercase() != TRC20_TRANSFER_TOPIC {
        return None;
    }

    // Parse the recipient address from topics[2] (indexed parameter)
    // In Tron, addresses are still represented as 32-byte values in logs
    let to_bytes_hex = topics[2].as_str()?.strip_prefix("0x")?;
    if to_bytes_hex.len() != 64 {
        return None;
    }

    // Extract the last 20 bytes (Ethereum-style address format)
    let to_address_hex = &to_bytes_hex[24..64]; // Last 20 bytes
    let to_address = format!("0x{}", to_address_hex);

    // Parse other fields
    let token_address = log.get("address")?.as_str()?.to_lowercase();
    let amount = parse_hex_u128(log.get("data")?.as_str()?).ok()?;
    let tx_hash = log.get("transactionHash")?.as_str()?.to_lowercase();
    let log_index = parse_hex_u64(log.get("logIndex")?.as_str()?).ok()? as i32;
    let block_number = parse_hex_u64(log.get("blockNumber")?.as_str()?).ok()?;
    let removed = log.get("removed").and_then(Value::as_bool).unwrap_or(false);

    Some(TronTransferLog {
        token_address,
        to_address,
        amount,
        tx_hash,
        log_index,
        block_number,
        removed,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn test_parse_trc20_transfer_log() {
        let log = json!({
            "address": "0xa614f803b6fd780986a42c78ec9c7f77e6ded13c",
            "topics": [
                "0xddf252ad1be2c89b69c2b068fc378daa952ba7f163c4a11628f55a4df523b3ef",
                "0x000000000000000000000000a614f803b6fd780986a42c78ec9c7f77e6ded13c",
                "0x000000000000000000000000b614f803b6fd780986a42c78ec9c7f77e6ded13c"
            ],
            "data": "0x0000000000000000000000000000000000000000000000000000000000000064",
            "transactionHash": "0x1234567890abcdef1234567890abcdef1234567890abcdef1234567890abcdef",
            "logIndex": "0x1",
            "blockNumber": "0x123456",
            "removed": false
        });

        let parsed = parse_trc20_transfer_log(&log);
        assert!(parsed.is_some());

        let transfer = parsed.unwrap();
        assert_eq!(
            transfer.token_address,
            "0xa614f803b6fd780986a42c78ec9c7f77e6ded13c"
        );
        assert_eq!(
            transfer.to_address,
            "0xb614f803b6fd780986a42c78ec9c7f77e6ded13c"
        );
        assert_eq!(transfer.amount, 100u128);
        assert_eq!(
            transfer.tx_hash,
            "0x1234567890abcdef1234567890abcdef1234567890abcdef1234567890abcdef"
        );
        assert_eq!(transfer.log_index, 1);
        assert_eq!(transfer.block_number, 0x123456);
        assert_eq!(transfer.removed, false);
    }

    #[test]
    fn test_parse_trc20_transfer_log_missing_fields() {
        let log = json!({
            "topics": ["0xddf252ad1be2c89b69c2b068fc378daa952ba7f163c4a11628f55a4df523b3ef"]
        });

        let parsed = parse_trc20_transfer_log(&log);
        assert!(parsed.is_none());
    }
}
