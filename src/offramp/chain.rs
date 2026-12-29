//! Chain reads for the off-ramp (feature `offramp`): the
//! merchant contract wallet's balances and the transfer
//! proof, all through the node's single RPC read client
//! (`crate::rpc`, clause C27.E1). Read-only; the node never
//! holds keys or signs. The transfer itself is built here
//! as calldata and signed by the merchant's browser wallet
//! (the escrow claim pattern).

use std::collections::HashMap;

use serde_json::json;
use sweeproute_core::evm::{format_eip55, keccak256, Address};

use super::{OfframpError, TransferVerifier};
use crate::rpc::{self, ChainRpcConfig};

fn selector(sig: &str) -> [u8; 4] {
    let h = keccak256(sig.as_bytes());
    [h[0], h[1], h[2], h[3]]
}

fn encode_address_word(addr: &Address) -> [u8; 32] {
    let mut word = [0u8; 32];
    word[12..].copy_from_slice(addr.as_slice());
    word
}

fn encode_u128_word(value: u128) -> [u8; 32] {
    let mut word = [0u8; 32];
    word[16..].copy_from_slice(&value.to_be_bytes());
    word
}

/// Calldata for the PartyWallet call the merchant's browser
/// wallet signs: `transferToken(token, to, amount)` on his
/// own contract wallet. Only the wallet's owner key can make
/// this call succeed on chain (contracts clause C19).
#[must_use]
pub fn encode_transfer_token_calldata(token: &Address, to: &Address, amount: u128) -> String {
    let mut buf = Vec::with_capacity(100);
    buf.extend_from_slice(&selector("transferToken(address,address,uint256)"));
    buf.extend_from_slice(&encode_address_word(token));
    buf.extend_from_slice(&encode_address_word(to));
    buf.extend_from_slice(&encode_u128_word(amount));
    format!("0x{}", hex::encode(buf))
}

/// Calldata for `availableBalance(address)` on a PartyWallet.
#[must_use]
pub fn encode_available_balance_calldata(token: &Address) -> String {
    let mut buf = Vec::with_capacity(36);
    buf.extend_from_slice(&selector("availableBalance(address)"));
    buf.extend_from_slice(&encode_address_word(token));
    format!("0x{}", hex::encode(buf))
}

/// Calldata for ERC-20 `balanceOf(address)`.
#[must_use]
pub fn encode_balance_of_calldata(holder: &Address) -> String {
    let mut buf = Vec::with_capacity(36);
    buf.extend_from_slice(&selector("balanceOf(address)"));
    buf.extend_from_slice(&encode_address_word(holder));
    format!("0x{}", hex::encode(buf))
}

async fn eth_call_u128(
    http: &reqwest::Client,
    urls: &[String],
    chain_id: u64,
    to: &Address,
    data: &str,
) -> Result<u128, String> {
    let result = rpc::call(
        http,
        urls,
        Some(chain_id),
        "eth_call",
        json!([{ "to": format_eip55(to), "data": data }, "latest"]),
    )
    .await
    .map_err(|e| e.to_string())?;
    let hex = result
        .as_str()
        .ok_or_else(|| "rpc eth_call missing result".to_string())?;
    rpc::parse_hex_u128(hex)
}

fn minor_i64(value: u128) -> Option<i64> {
    i64::try_from(value).ok()
}

/// The wallet's raw token balance (minor units), or `None`
/// when the read fails. A failed read is shown as unknown,
/// never as zero.
pub async fn fetch_token_balance_minor(
    http: &reqwest::Client,
    config: &ChainRpcConfig,
    token: &Address,
    holder: &Address,
) -> Option<i64> {
    let value = eth_call_u128(
        http,
        &config.rpc_urls,
        config.chain_id,
        token,
        &encode_balance_of_calldata(holder),
    )
    .await
    .ok()?;
    minor_i64(value)
}

/// The PartyWallet's available balance for `token` (minor
/// units): the raw balance minus fees the wallet's code has
/// accrued and any hard-cap pause effect. `None` when the
/// wallet does not answer the call (not a PartyWallet, or
/// the read failed) — the caller shows the raw balance
/// labelled as such instead of inventing an available figure.
pub async fn fetch_available_balance_minor(
    http: &reqwest::Client,
    config: &ChainRpcConfig,
    wallet: &Address,
    token: &Address,
) -> Option<i64> {
    let value = eth_call_u128(
        http,
        &config.rpc_urls,
        config.chain_id,
        wallet,
        &encode_available_balance_calldata(token),
    )
    .await
    .ok()?;
    minor_i64(value)
}

/// [`TransferVerifier`] over the node's configured RPC
/// endpoints: the receipt must exist, be successful, and be
/// deep enough (the chain config's confirmation count).
/// This proves the transfer is final on chain; that it
/// arrived at the right place is the venue credit report's
/// half of the driver's both-proofs rule — a transfer to a
/// wrong address is never credited by the venue, so the job
/// cannot advance on the receipt alone. Any read failure is
/// "no proof yet", never an error and never a pass.
pub struct ChainTransferVerifier {
    http: reqwest::Client,
    rpcs: HashMap<u64, ChainRpcConfig>,
}

impl ChainTransferVerifier {
    /// Build from the node's chain RPC configs.
    #[must_use]
    pub fn new(http: reqwest::Client, rpcs: HashMap<u64, ChainRpcConfig>) -> Self {
        Self { http, rpcs }
    }
}

impl TransferVerifier for ChainTransferVerifier {
    async fn transfer_confirmed(&self, chain_id: u64, tx_hash: &str) -> Result<bool, OfframpError> {
        let Some(config) = self.rpcs.get(&chain_id) else {
            return Ok(false);
        };
        let receipt = rpc::call(
            &self.http,
            &config.rpc_urls,
            Some(chain_id),
            "eth_getTransactionReceipt",
            json!([tx_hash]),
        )
        .await;
        let Ok(receipt) = receipt else {
            return Ok(false);
        };
        if receipt.is_null() {
            return Ok(false);
        }
        if receipt.get("status").and_then(|v| v.as_str()) != Some("0x1") {
            return Ok(false);
        }
        // Depth: the receipt block must be at least the
        // configured confirmations behind the current head.
        let (Some(block_hex), Ok(head)) = (
            receipt
                .get("blockNumber")
                .and_then(|v| v.as_str())
                .map(str::to_string),
            rpc::call(
                &self.http,
                &config.rpc_urls,
                Some(chain_id),
                "eth_blockNumber",
                json!([]),
            )
            .await,
        ) else {
            return Ok(false);
        };
        let Ok(receipt_block) = rpc::parse_hex_u64(&block_hex) else {
            return Ok(false);
        };
        let Some(head_hex) = head.as_str() else {
            return Ok(false);
        };
        let Ok(head_block) = rpc::parse_hex_u64(head_hex) else {
            return Ok(false);
        };
        Ok(head_block >= receipt_block + config.confirmations.saturating_sub(1))
    }
}

#[cfg(test)]
mod tests {
    use sweeproute_core::evm::parse_address;

    use super::*;

    #[test]
    fn calldata_shapes_are_exact() {
        let token = parse_address("0x1111111111111111111111111111111111111111").expect("token");
        let to = parse_address("0x2222222222222222222222222222222222222222").expect("to");
        let data = encode_transfer_token_calldata(&token, &to, 100);
        assert!(data.starts_with("0x"));
        // 4 selector + 3 words of 32 bytes, hex encoded.
        assert_eq!(data.len(), 2 + (4 + 96) * 2);
        assert!(data.ends_with(&format!("{:064x}", 100)));
        let available = encode_available_balance_calldata(&token);
        assert_eq!(available.len(), 2 + (4 + 32) * 2);
        let balance = encode_balance_of_calldata(&to);
        assert_eq!(balance.len(), 2 + (4 + 32) * 2);
        // The three selectors differ.
        assert_ne!(&data[..10], &available[..10]);
        assert_ne!(&available[..10], &balance[..10]);
    }
}
