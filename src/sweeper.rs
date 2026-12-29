//! Automated SmartSweep batcher & unsigned `SweepFactory.sweepMany()` calldata builder.
//! Fee quotes and calldata encoding live in the shared `sweeproute-core`
//! crate at the pinned rev (C21.E4/E5); this module only builds batch
//! items from candidates and applies the core dispatch guard.

use std::{collections::HashMap, time::Duration};

use sweeproute_core::evm::{
    encode_sweep_many_calldata, format_eip55, parse_address, parse_bytes32, validate_sweep_batch,
    Address, DepositTerms, SweepItem, ZERO_ADDRESS,
};
use sweeproute_core::fees::{quote_split, SplitRequest};
use time::OffsetDateTime;
use tokio::sync::watch;
use tracing::{info, warn};
use uuid::Uuid;

use crate::db::{NodeDb, SweepCandidate};
use crate::rpc::{self, RpcError};

pub mod reconcile;

pub fn should_trigger_sweep(
    waiting_total: u128,
    min_sweep_amount: u128,
    max_sweep_wait_secs: i64,
    last_swept_at: Option<OffsetDateTime>,
    now: OffsetDateTime,
    manual: bool,
) -> bool {
    if waiting_total == 0 {
        return false;
    }
    if manual {
        return true;
    }
    if min_sweep_amount > 0 && waiting_total >= min_sweep_amount {
        return true;
    }
    match last_swept_at {
        None => true,
        Some(ts) => (now - ts).whole_seconds() >= max_sweep_wait_secs,
    }
}

pub fn build_calldata_from_candidates(
    candidates: &[SweepCandidate],
) -> Result<(String, u128), String> {
    let mut items = Vec::with_capacity(candidates.len());
    let mut total: u128 = 0;
    for c in candidates {
        let amt: u128 = c
            .received_amount
            .parse()
            .map_err(|_| format!("invalid received_amount: {}", c.received_amount))?;
        let min_gross: u128 = c
            .min_gross_amount
            .parse()
            .map_err(|_| format!("invalid min_gross_amount: {}", c.min_gross_amount))?;
        let operator_collector = parse_address(&c.operator_collector).map_err(|e| e.to_string())?;
        // Core CORE-1 (C21.E4): ceiling fees matching Solidity, and
        // zero-fee terms (collector present with 0 operator bps) are
        // unsweepable, so a legacy candidate in that state is refused
        // here instead of being swept for a net the factory would not pay.
        let split = quote_split(&SplitRequest {
            amount: amt,
            token_decimals: c.expected_decimals as u8,
            flat_fee_usd_micros: c.flat_fee_usd_micros as u32,
            platform_fee_bps: c.platform_fee_bps as u16,
            operator_fee_bps: c.operator_fee_bps as u16,
            has_operator: operator_collector != ZERO_ADDRESS,
            customer_pays: false,
        })
        .map_err(|e| e.to_string())?;
        if !split.sweepable || split.net_amount == 0 {
            return Err(format!("refusing dust/zero-net candidate {}", c.payment_id));
        }
        total = total.saturating_add(amt);
        items.push(SweepItem {
            terms: DepositTerms {
                recipient: parse_address(&c.recipient_address).map_err(|e| e.to_string())?,
                operator_collector,
                order_id: parse_bytes32(&c.order_id_bytes32).map_err(|e| e.to_string())?,
                token: parse_address(&c.token_address).map_err(|e| e.to_string())?,
                expected_decimals: c.expected_decimals as u8,
                flat_fee_usd_micros: c.flat_fee_usd_micros as u32,
                platform_fee_bps: c.platform_fee_bps as u16,
                operator_fee_bps: c.operator_fee_bps as u16,
                min_gross_amount: min_gross,
            },
            min_net_amount: split.net_amount,
        });
    }
    // Dispatch guard (C11.E3/C21.E5): encoding is pure in core, so the
    // node refuses empty/over-size batches and zero min-net here.
    validate_sweep_batch(&items).map_err(|e| e.to_string())?;
    Ok((encode_sweep_many_calldata(&items), total))
}

/// Validates a confirm-sweep request strictly requires a 32-byte txHash AND verified on-chain receipt success.
pub fn validate_chain_confirmation(
    tx_hash: Option<&str>,
    receipt_status_hex: Option<&str>,
) -> Result<String, String> {
    let raw = tx_hash
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or("txHash is required (cannot confirm without on-chain tx)")?;
    parse_bytes32(raw).map_err(|e| e.to_string())?;
    match receipt_status_hex.map(str::trim) {
        Some("0x1" | "0x01") => Ok(raw.to_lowercase()),
        Some("0x0" | "0x00") => Err("on-chain transaction reverted (status 0x0)".to_string()),
        _ => Err("on-chain receipt missing or unconfirmed (expected status 0x1)".to_string()),
    }
}

pub const BATCH_SWEEP_COMPLETED_TOPIC: &str =
    "0xe9fc6e4660911c2a56deab460c886890db086d7396941a7cf9c01d218c8d82d4";

#[derive(Debug, PartialEq, Eq)]
pub enum SweepVerificationError {
    Reverted,
    /// Every configured RPC endpoint was unavailable, so the proof
    /// could not be read. The batch stays locked exactly as it was.
    Availability(String),
    Other(String),
}

impl std::fmt::Display for SweepVerificationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Reverted => write!(f, "on-chain transaction reverted (status 0x0)"),
            Self::Availability(message) | Self::Other(message) => f.write_str(message),
        }
    }
}

impl From<String> for SweepVerificationError {
    fn from(message: String) -> Self {
        Self::Other(message)
    }
}

impl From<RpcError> for SweepVerificationError {
    fn from(error: RpcError) -> Self {
        if error.is_availability() {
            Self::Availability(error.to_string())
        } else {
            Self::Other(error.to_string())
        }
    }
}

impl From<&str> for SweepVerificationError {
    fn from(message: &str) -> Self {
        Self::Other(message.to_string())
    }
}

/// Pure validator verifying a sweep transaction & receipt exactly match the batch's submitted terms.
#[allow(clippy::too_many_arguments)]
pub fn validate_sweep_tx_match(
    expected_tx_hash: &str,
    expected_chain_id: u64,
    got_chain_id: u64,
    expected_factory: &str,
    expected_calldata: &str,
    latest_block: u64,
    required_confirmations: u64,
    tx_obj: &serde_json::Value,
    receipt_obj: &serde_json::Value,
) -> Result<String, SweepVerificationError> {
    if got_chain_id != expected_chain_id {
        return Err(SweepVerificationError::Other(format!(
            "RPC chainId mismatch: expected {expected_chain_id}, got {got_chain_id}"
        )));
    }
    let clean_tx = expected_tx_hash.trim().to_lowercase();
    parse_bytes32(&clean_tx).map_err(|e| e.to_string())?;

    if tx_obj.is_null() {
        return Err(SweepVerificationError::Other(
            "on-chain transaction not found".to_string(),
        ));
    }
    if receipt_obj.is_null() {
        return Err(SweepVerificationError::Other(
            "on-chain receipt missing or unconfirmed".to_string(),
        ));
    }

    // The RPC answers must be about the exact stored tx, not some other
    // successful sweep: bind both hash fields (a buggy/malicious RPC
    // returning a different tx/receipt must not confirm this batch).
    let tx_hash_field = tx_obj.get("hash").and_then(|v| v.as_str()).unwrap_or("");
    let rc_hash_field = receipt_obj
        .get("transactionHash")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    if !tx_hash_field.eq_ignore_ascii_case(&clean_tx)
        || !rc_hash_field.eq_ignore_ascii_case(&clean_tx)
    {
        return Err(SweepVerificationError::Other(
            "tx/receipt hash does not match batch's submitted txHash".to_string(),
        ));
    }
    // sweepMany is non-payable; a value-bearing tx is not our submission.
    if let Some(value) = tx_obj.get("value").and_then(|v| v.as_str())
        && crate::rpc::parse_hex_u64(value).unwrap_or(u64::MAX) != 0
    {
        return Err(SweepVerificationError::Other(
            "sweep tx carries native value; refusing to confirm".to_string(),
        ));
    }

    let tx_to = tx_obj
        .get("to")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_lowercase();
    let rc_to = receipt_obj
        .get("to")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_lowercase();
    let exp_fac = expected_factory.trim().to_lowercase();
    if tx_to != exp_fac || rc_to != exp_fac {
        return Err(SweepVerificationError::Other(format!(
            "tx target factory mismatch: expected {exp_fac}, got tx.to={tx_to} receipt.to={rc_to}"
        )));
    }

    let tx_input = tx_obj
        .get("input")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_lowercase();
    let exp_data = expected_calldata.trim().to_lowercase();
    if exp_data.is_empty() || tx_input != exp_data {
        return Err(SweepVerificationError::Other(
            "tx calldata does not match batch sweepMany() calldata".to_string(),
        ));
    }

    let blk_hex = receipt_obj
        .get("blockNumber")
        .and_then(|v| v.as_str())
        .ok_or("receipt missing blockNumber")?;
    let tx_block = crate::rpc::parse_hex_u64(blk_hex)?;
    let confs = if latest_block >= tx_block {
        latest_block - tx_block + 1
    } else {
        0
    };
    if confs < required_confirmations.max(1) {
        return Err(SweepVerificationError::Other(format!(
            "insufficient confirmations: got {confs}, required {}",
            required_confirmations.max(1)
        )));
    }

    let status_hex = receipt_obj.get("status").and_then(|v| v.as_str());
    if matches!(status_hex.map(str::trim), Some("0x0" | "0x00")) {
        return Err(SweepVerificationError::Reverted);
    }
    validate_chain_confirmation(Some(&clean_tx), status_hex)
        .map_err(SweepVerificationError::Other)?;

    let logs = receipt_obj
        .get("logs")
        .and_then(|v| v.as_array())
        .ok_or("receipt missing logs")?;
    let batch_event = logs.iter().find(|l| {
        let addr_ok = l
            .get("address")
            .and_then(|v| v.as_str())
            .is_some_and(|a| a.eq_ignore_ascii_case(&exp_fac));
        let topic_ok = l
            .get("topics")
            .and_then(|v| v.as_array())
            .and_then(|ts| ts.first())
            .and_then(|v| v.as_str())
            .is_some_and(|t| t.eq_ignore_ascii_case(BATCH_SWEEP_COMPLETED_TOPIC));
        addr_ok && topic_ok
    });
    let Some(batch_event) = batch_event else {
        return Err(SweepVerificationError::Other(
            "receipt missing BatchSweepCompleted event from pinned factory".to_string(),
        ));
    };
    // SweepFactory emits BatchSweepCompleted(totalItems, sweptCount,
    // emptyCount, skippedCount, failedCount) even when every item was
    // skipped/failed and the tx still succeeds (status 0x1). Presence of
    // the event therefore proves nothing: require all items swept.
    // Batch item count is the second ABI word of the exact calldata
    // (selector 4 + offset 32 + length 32, then 320 bytes per item).
    let calldata_bytes = hex::decode(exp_data.strip_prefix("0x").unwrap_or(&exp_data))
        .map_err(|e| format!("stored calldata is not hex: {e}"))?;
    if calldata_bytes.len() < 68 || (calldata_bytes.len() - 68) % 320 != 0 {
        return Err(SweepVerificationError::Other(
            "stored calldata is not a well-formed sweepMany() batch".to_string(),
        ));
    }
    let item_count = u64::from_be_bytes(
        calldata_bytes[60..68]
            .try_into()
            .map_err(|_| "stored calldata missing item count".to_string())?,
    );
    if item_count == 0 || item_count as usize != (calldata_bytes.len() - 68) / 320 {
        return Err(SweepVerificationError::Other(
            "stored calldata item count does not match its length".to_string(),
        ));
    }
    let data_hex = batch_event
        .get("data")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .strip_prefix("0x")
        .unwrap_or("");
    let data =
        hex::decode(data_hex).map_err(|e| format!("BatchSweepCompleted data not hex: {e}"))?;
    if data.len() != 160 {
        return Err(SweepVerificationError::Other(
            "BatchSweepCompleted data must be 5 uint256 counts".to_string(),
        ));
    }
    let count = |i: usize| -> u64 {
        // Counts are small; any non-zero high byte means a bogus log.
        if data[i * 32..i * 32 + 24].iter().any(|b| *b != 0) {
            return u64::MAX;
        }
        u64::from_be_bytes(
            data[i * 32 + 24..(i + 1) * 32]
                .try_into()
                .unwrap_or([u8::MAX; 8]),
        )
    };
    let (total, swept, empty, skipped, failed) = (count(0), count(1), count(2), count(3), count(4));
    if total != item_count || swept != total || empty != 0 || skipped != 0 || failed != 0 {
        return Err(SweepVerificationError::Other(format!(
            "BatchSweepCompleted counts total={total} swept={swept} empty={empty} skipped={skipped} failed={failed} do not prove all {item_count} items swept"
        )));
    }

    Ok(clean_tx)
}

/// Fetches chainId, blockNumber, tx, and receipt from RPC and verifies
/// exact sweep batch match. The whole proof sequence stays pinned to one
/// endpoint and is retried on the next endpoint only when it failed on
/// availability, so answers from two endpoints never mix (C27.E3) and a
/// semantic answer is never shopped for a different one.
#[allow(clippy::too_many_arguments)]
pub async fn verify_sweep_tx_on_chain(
    http: &reqwest::Client,
    rpc_urls: &[String],
    expected_chain_id: u64,
    expected_factory: &str,
    expected_calldata: &str,
    expected_tx_hash: &str,
    required_confirmations: u64,
) -> Result<String, SweepVerificationError> {
    if rpc_urls.is_empty() {
        return Err(SweepVerificationError::Availability(
            "RPC not configured for sweep receipt verification".to_string(),
        ));
    }
    let mut last_error = None;
    for rpc_url in rpc_urls {
        match verify_sweep_tx_on_endpoint(
            http,
            rpc_url,
            expected_chain_id,
            expected_factory,
            expected_calldata,
            expected_tx_hash,
            required_confirmations,
        )
        .await
        {
            Ok(verified) => return Ok(verified),
            Err(error @ SweepVerificationError::Availability(_)) => last_error = Some(error),
            Err(error) => return Err(error),
        }
    }
    Err(last_error.unwrap_or_else(|| {
        SweepVerificationError::Availability(
            "RPC not configured for sweep receipt verification".to_string(),
        )
    }))
}

#[allow(clippy::too_many_arguments)]
async fn verify_sweep_tx_on_endpoint(
    http: &reqwest::Client,
    rpc_url: &str,
    expected_chain_id: u64,
    expected_factory: &str,
    expected_calldata: &str,
    expected_tx_hash: &str,
    required_confirmations: u64,
) -> Result<String, SweepVerificationError> {
    let cid_val = rpc::call_single(http, rpc_url, "eth_chainId", serde_json::json!([])).await?;
    let got_chain = crate::rpc::parse_hex_u64(cid_val.as_str().unwrap_or("0x0"))?;
    let blk_val = rpc::call_single(http, rpc_url, "eth_blockNumber", serde_json::json!([])).await?;
    let latest_block = crate::rpc::parse_hex_u64(blk_val.as_str().unwrap_or("0x0"))?;
    let tx_obj = rpc::call_single(
        http,
        rpc_url,
        "eth_getTransactionByHash",
        serde_json::json!([expected_tx_hash]),
    )
    .await?;
    let receipt_obj = rpc::call_single(
        http,
        rpc_url,
        "eth_getTransactionReceipt",
        serde_json::json!([expected_tx_hash]),
    )
    .await?;
    validate_sweep_tx_match(
        expected_tx_hash,
        expected_chain_id,
        got_chain,
        expected_factory,
        expected_calldata,
        latest_block,
        required_confirmations,
        &tx_obj,
        &receipt_obj,
    )
}

/// Distinguishes definite pre-broadcast rejections (safe to requeue) from ambiguous outcomes
/// (timeout/drop/5xx/bad JSON) which MUST transition to `submission_unknown` without requeuing.
#[derive(Debug, PartialEq, Eq)]
pub enum RelayerSubmitError {
    DefiniteReject(String),
    Ambiguous(String),
}

impl std::fmt::Display for RelayerSubmitError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::DefiniteReject(m) => write!(f, "definite reject: {m}"),
            Self::Ambiguous(m) => write!(f, "ambiguous outcome: {m}"),
        }
    }
}

/// Extract a short, log-safe reason from a relayer error body: prefer a
/// JSON `error`/`message` string, else the raw text; control characters
/// stripped, length capped. Never echoes credentials: relayer error
/// bodies must not contain them, and the cap bounds any leak.
pub fn sanitize_relayer_reason(body: &str) -> String {
    let raw = serde_json::from_str::<serde_json::Value>(body)
        .ok()
        .and_then(|v| {
            ["error", "message", "reason"]
                .iter()
                .find_map(|k| v.get(k).and_then(|x| x.as_str()).map(str::to_string))
        })
        .unwrap_or_else(|| body.to_string());
    // The reason is stored and sent in sweep.failed webhooks, so strip
    // anything URL- or token-shaped before it can leave the node.
    raw.split_whitespace()
        .map(|w| {
            if w.contains("://") || w.len() > 40 {
                "[redacted]"
            } else {
                w
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .filter(|c| !c.is_control())
        .take(300)
        .collect::<String>()
        .trim()
        .to_string()
}

/// Submits unsigned `sweepMany()` calldata to an external gas-only relayer service (`RELAYER_URL`)
/// with a deterministic batch `idempotency_key` and optional Bearer `RELAYER_AUTH_TOKEN`.
pub async fn submit_batch_via_relayer_idempotent(
    http: &reqwest::Client,
    relayer_url: &str,
    relayer_auth_token: Option<&str>,
    idempotency_key: &str,
    chain_id: u64,
    factory_address: &str,
    calldata: &str,
) -> Result<String, RelayerSubmitError> {
    let mut req = http
        .post(relayer_url)
        .header("Idempotency-Key", idempotency_key)
        .json(&serde_json::json!({
            "idempotencyKey": idempotency_key,
            "chainId": chain_id,
            "to": factory_address,
            "value": "0",
            "data": calldata,
        }));
    if let Some(tok) = relayer_auth_token.map(str::trim).filter(|s| !s.is_empty()) {
        req = req.bearer_auth(tok);
    }

    let resp = req
        .send()
        .await
        .map_err(|e| RelayerSubmitError::Ambiguous(format!("relayer HTTP error: {e}")))?;
    let status = resp.status();
    if !status.is_success() {
        // Capture the relayer's own reason (sanitized, truncated): a bare
        // "HTTP 422" left operators blind to revert vs gas vs allowlist.
        let body = resp.text().await.unwrap_or_default();
        let reason = sanitize_relayer_reason(&body);
        let suffix = if reason.is_empty() {
            String::new()
        } else {
            format!(": {reason}")
        };
        if status.is_client_error()
            && status != reqwest::StatusCode::REQUEST_TIMEOUT
            && status != reqwest::StatusCode::CONFLICT
            && status != reqwest::StatusCode::TOO_MANY_REQUESTS
        {
            return Err(RelayerSubmitError::DefiniteReject(format!(
                "relayer rejected batch: HTTP {status}{suffix}"
            )));
        }
        return Err(RelayerSubmitError::Ambiguous(format!(
            "relayer ambiguous HTTP {status}{suffix}"
        )));
    }
    let val: serde_json::Value = resp
        .json()
        .await
        .map_err(|e| RelayerSubmitError::Ambiguous(format!("relayer JSON decode error: {e}")))?;
    let tx_hash = val.get("txHash").and_then(|v| v.as_str()).ok_or_else(|| {
        RelayerSubmitError::Ambiguous("relayer response missing txHash".to_string())
    })?;
    parse_bytes32(tx_hash)
        .map_err(|e| RelayerSubmitError::Ambiguous(format!("invalid relayer txHash: {e}")))?;
    Ok(tx_hash.to_lowercase())
}

/// C8.E3: true when the relayer gas balance is below the operator
/// threshold. A zero threshold disables the alert. The evaluation
/// lives in the alerts module when it is compiled in.
#[cfg(feature = "alerts")]
pub use crate::alerts::relayer_gas_alert;
#[cfg(not(feature = "alerts"))]
pub fn relayer_gas_alert(balance_wei: u128, min_gas_wei: u128) -> bool {
    min_gas_wei > 0 && balance_wei < min_gas_wei
}

/// C8.E3: read the relayer wallet balance on each configured chain and
/// log an ALERT when it is low or unreadable. Read-only; moves no funds.
async fn check_relayer_gas(
    http: &reqwest::Client,
    chain_rpcs: &HashMap<u64, crate::rpc::ChainRpcConfig>,
    relayer_address: &str,
    min_gas_wei: u128,
) {
    for (chain_id, cfg) in chain_rpcs {
        let params = serde_json::json!([relayer_address, "latest"]);
        match rpc::call(
            http,
            &cfg.rpc_urls,
            Some(*chain_id),
            "eth_getBalance",
            params,
        )
        .await
        {
            Ok(value) => {
                let balance = value
                    .as_str()
                    .and_then(|s| crate::rpc::parse_hex_u128(s).ok());
                match balance {
                    Some(balance) if relayer_gas_alert(balance, min_gas_wei) => {
                        warn!(chain_id, balance_wei = %balance, min_gas_wei = %min_gas_wei, "ALERT: relayer gas balance low; sweeps will stall until the relayer wallet is funded (manual sweep trigger remains available)");
                    }
                    Some(_) => {}
                    None => {
                        warn!(chain_id, "ALERT: relayer gas balance unreadable (malformed eth_getBalance result)");
                    }
                }
            }
            Err(error) => {
                warn!(chain_id, error = %error, "ALERT: relayer gas balance check failed on every RPC endpoint");
            }
        }
    }
}

pub async fn run_sweeper_loop(
    db: NodeDb,
    factories: HashMap<u64, Address>,
    chain_rpcs: HashMap<u64, crate::rpc::ChainRpcConfig>,
    mut shutdown: watch::Receiver<bool>,
) {
    let interval_secs: u64 = crate::env_number_or("SWEEPER_INTERVAL_SECS", 60).clamp(10, 3600);
    let stuck_alert_secs: i64 = crate::env_number_or("SWEEP_STUCK_ALERT_SECS", 900).max(60);
    // C8.E4 reconciliation of stuck batches; SWEEP_RECONCILE=0 disables.
    let reconcile_enabled = crate::env_non_empty("SWEEP_RECONCILE").as_deref() != Some("0");
    let reconcile_after_secs: i64 =
        crate::env_number_or("SWEEP_RECONCILE_AFTER_SECS", stuck_alert_secs).max(60);
    let relayer_url = crate::env_non_empty("RELAYER_URL");
    // Relayer bearer token behind a secret:// reference when
    // configured that way; an unresolved reference disables relayer
    // submission rather than sending unauthenticated (fail-closed).
    let mut relayer_url = relayer_url;
    let relayer_token = match crate::secrets::env_secret_or_plain("RELAYER_AUTH_TOKEN") {
        Ok(value) => value,
        Err(error) => {
            warn!(error = %error, "ALERT: relayer auth token reference unresolved; relayer submission disabled (fail-closed)");
            relayer_url = None;
            None
        }
    };
    // The token is optional (C8), but a configured relayer with no
    // token under either name the node reads is the signature of a
    // deployment variable-name mismatch: submission would proceed
    // unauthenticated and stall on relayer rejects. Name it loudly
    // at startup instead of failing silently per batch.
    if relayer_url.is_some() && relayer_token.is_none() {
        warn!(
            "ALERT: RELAYER_URL is configured but no relayer token was found under \
             RELAYER_AUTH_TOKEN or RELAYER_AUTH_TOKEN_REF; batches will be submitted \
             without a Bearer token - if the relayer requires auth, check the \
             deployment variable name first"
        );
    }
    let relayer_address = crate::env_non_empty("RELAYER_ADDRESS");
    let relayer_min_gas_wei: u128 = std::env::var("RELAYER_MIN_GAS_WEI")
        .ok()
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(1_000_000_000_000_000);
    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .build()
        .expect("sweeper http client");

    info!(
        interval_secs,
        relayer = relayer_url.is_some(),
        relayer_auth = relayer_token.is_some(),
        "SmartSweep batcher worker started"
    );
    let mut ticker = tokio::time::interval(Duration::from_secs(interval_secs));

    loop {
        tokio::select! {
            _ = ticker.tick() => {
                if let Some(address) = relayer_address.as_deref() {
                    check_relayer_gas(&http, &chain_rpcs, address, relayer_min_gas_wei).await;
                }
                let tenants: Vec<Uuid> = db.list_tenant_ids().await.unwrap_or_default();

                // 1. Poll already-submitted batches for auto-confirmation / verified revert requeue, and alert on stuck ones.
                for &tid in &tenants {
                    for b in db.list_batches_for_polling(tid).await.unwrap_or_default() {
                        let age_secs = (OffsetDateTime::now_utc() - b.created_at).whole_seconds();
                        if b.status == "submission_unknown" {
                            if reconcile_enabled && age_secs >= reconcile_after_secs {
                                reconcile::try_reconcile(&db, &http, &chain_rpcs, tid, &b).await;
                            } else if age_secs >= stuck_alert_secs {
                                warn!(batch_id = %b.id, tenant = %tid, age_secs, "ALERT: sweep batch stuck in submission_unknown (payments stay locked until on-chain reconciliation proof)");
                            }
                            continue;
                        }
                        if let (Some(tx_hash), Some(fac), Some(calldata), Some(rpc_cfg)) = (
                            b.tx_hash.as_deref(),
                            b.factory_address.as_deref(),
                            b.calldata.as_deref(),
                            chain_rpcs.get(&(b.chain_id as u64)),
                        ) {
                            match verify_sweep_tx_on_chain(
                                &http,
                                &rpc_cfg.rpc_urls,
                                b.chain_id as u64,
                                fac,
                                calldata,
                                tx_hash,
                                rpc_cfg.confirmations,
                            )
                            .await
                            {
                                Ok(verified) => {
                                    match db.mark_batch_confirmed(tid, b.id, Some(&verified)).await {
                                        Ok(true) => info!(batch_id = %b.id, %verified, "auto-confirmed sweep batch from verified on-chain receipt"),
                                        Ok(false) => warn!(batch_id = %b.id, %verified, "verified sweep tx no longer matched a submitted batch"),
                                        Err(e) => warn!(batch_id = %b.id, %verified, error = %e, "failed to persist verified sweep confirmation"),
                                    }
                                }
                                Err(SweepVerificationError::Reverted) => {
                                    let reason = "verified on-chain transaction reverted (status 0x0)";
                                    match db.requeue_reverted_batch(tid, b.id, reason).await {
                                        Ok(true) => warn!(batch_id = %b.id, error = reason, "sweep tx verified reverted (0x0); unlocked payments for retry"),
                                        Ok(false) => warn!(batch_id = %b.id, "verified reverted sweep tx no longer matched a submitted batch"),
                                        Err(e) => warn!(batch_id = %b.id, error = %e, "failed to persist verified revert; payments remain locked"),
                                    }
                                }
                                Err(SweepVerificationError::Availability(e)) => {
                                    if age_secs >= stuck_alert_secs {
                                        warn!(batch_id = %b.id, age_secs, error = %e, "ALERT: submitted sweep batch not yet confirmed (RPC unavailable)");
                                    }
                                }
                                Err(SweepVerificationError::Other(e)) => {
                                    // Tx missing / never landed / swept by
                                    // someone else: proof-gated reconcile.
                                    if reconcile_enabled && age_secs >= reconcile_after_secs {
                                        reconcile::try_reconcile(&db, &http, &chain_rpcs, tid, &b).await;
                                    } else if age_secs >= stuck_alert_secs {
                                        warn!(batch_id = %b.id, age_secs, error = %e, "ALERT: submitted sweep batch not yet confirmed");
                                    }
                                }
                            }
                        }
                    }
                }

                // 2. Claim newly confirmed payments into durable queued batches (idempotency_key = batch.id).
                for (&chain_id, factory) in &factories {
                    let factory_hex = format_eip55(factory);
                    for &tid in &tenants {
                        match db.queue_due_sweep_batch(chain_id as i64, &factory_hex, tid, false).await {
                            Ok(Some(batch)) => {
                                info!(batch_id = %batch.id, tenant = %tid, chain_id, items = batch.item_count, "queued SmartSweep batch");
                            }
                            Ok(None) => {}
                            Err(e) => warn!(chain_id, tenant = %tid, error = %e, "SmartSweep cycle error"),
                        }
                    }
                }

                // 3. Submit queued batches (including those surviving restarts) with durable idempotency key.
                if let Some(url) = relayer_url.as_deref() {
                    for &tid in &tenants {
                        for batch in db.list_queued_batches_for_submission(tid).await.unwrap_or_default() {
                            if let (Some(factory_hex), Some(calldata)) = (
                                batch.factory_address.as_deref(),
                                batch.calldata.as_deref(),
                            ) {
                                let idem_key = batch.id.to_string();
                                let first_attempt = match db.record_batch_submission_attempt(tid, batch.id, &idem_key).await {
                                    Ok(first) => first,
                                    Err(e) => {
                                        warn!(batch_id = %batch.id, error = %e, "failed to record submission attempt; skipping broadcast");
                                        continue;
                                    }
                                };
                                match submit_batch_via_relayer_idempotent(
                                    &http,
                                    url,
                                    relayer_token.as_deref(),
                                    &idem_key,
                                    batch.chain_id as u64,
                                    factory_hex,
                                    calldata,
                                )
                                .await
                                {
                                    Ok(tx_hash) => {
                                        match db.mark_batch_submitted(tid, batch.id, &tx_hash).await {
                                            Ok(true) => info!(batch_id = %batch.id, %tx_hash, "relayer submitted sweepMany()"),
                                            // Broadcast happened but we could not record it:
                                            // lock the batch for reconciliation, never resubmit blind.
                                            Ok(false) => {
                                                warn!(batch_id = %batch.id, %tx_hash, "ALERT: relayer broadcast but mark_batch_submitted matched no queued batch; marking submission_unknown");
                                                let _ = db.mark_batch_submission_unknown(tid, batch.id, "broadcast tx not recorded (state changed)").await;
                                            }
                                            Err(e) => {
                                                warn!(batch_id = %batch.id, %tx_hash, error = %e, "ALERT: relayer broadcast but recording tx failed; marking submission_unknown");
                                                let _ = db.mark_batch_submission_unknown(tid, batch.id, &format!("broadcast tx recording failed: {e}")).await;
                                            }
                                        }
                                    }
                                    Err(RelayerSubmitError::DefiniteReject(e)) if first_attempt => {
                                        warn!(batch_id = %batch.id, error = %e, "relayer definitely rejected first attempt before broadcast; requeuing");
                                        let _ = db.requeue_failed_batch(tid, batch.id, Some(&e)).await;
                                    }
                                    Err(RelayerSubmitError::DefiniteReject(e)) => {
                                        // A prior attempt may have broadcast before a
                                        // crash; this rejection proves nothing about it.
                                        warn!(batch_id = %batch.id, error = %e, "ALERT: relayer rejected replay after prior attempt; marking submission_unknown (payments stay locked)");
                                        let _ = db.mark_batch_submission_unknown(tid, batch.id, &e).await;
                                    }
                                    Err(RelayerSubmitError::Ambiguous(e)) => {
                                        warn!(batch_id = %batch.id, error = %e, "ALERT: ambiguous relayer outcome; marking submission_unknown (payments stay locked)");
                                        let _ = db.mark_batch_submission_unknown(tid, batch.id, &e).await;
                                    }
                                }
                            }
                        }
                    }
                }
            }
            _ = shutdown.changed() => {
                if *shutdown.borrow() {
                    info!("SmartSweep batcher worker stopped");
                    break;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
