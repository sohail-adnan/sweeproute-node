//! Issuer blacklist monitoring (feature `blacklist-monitor`,
//! CONTRACTS C33, FREEZE-PLAYBOOK Layer E step 2).
//!
//! The watcher-side companion that learns the Tether and
//! Circle blacklist state of the addresses SweepRoute cares
//! about — the per-chain factory, the platform collector, the
//! operator collector wallets, the merchant recipient (party)
//! wallets and the deposit addresses of still-open invoices —
//! for the one pinned stablecoin of each supported chain.
//!
//! How it reads: every chain read goes through `crate::rpc`,
//! the single RPC client of C27.E1 — no second client, no new
//! provider stack. Two read shapes per check cycle, exactly as
//! the playbook specifies: the token's blacklist events inside
//! the scan window (fast signal, with the transaction that
//! raised them) and one blacklist state call per target at the
//! latest block (the authority — it corrects any event the
//! window missed, and a state the events predate). Selectors
//! and event topics are computed with the shared core's
//! `keccak256`; nothing is hardcoded from memory, and the unit
//! tests assert the encodings are internally consistent.
//!
//! What a detection does, and never does: it raises an alert
//! through the node's alert path (the structured `ALERT:` log
//! line of `crate::alerts`), writes an audit row, and — only
//! when the auto-pause switch is on — pauses the affected
//! party's NEW invoices. It never moves funds, never sweeps,
//! and never touches an existing deposit: only the issuer can
//! release frozen money (FREEZE-PLAYBOOK Layer C), so the
//! monitor's whole job is early warning plus stopping new
//! exposure.
//!
//! The auto-pause switch: the playbook asks for a signed-policy
//! flag, default OFF. The signed config the cloud signs today
//! cannot carry a new flag — its module mask is a closed
//! seven-bit set that validation rejects beyond — so the
//! switch is the central-config key `BLACKLIST_AUTO_PAUSE`
//! (exact `true`, default OFF) read through the single
//! function [`auto_pause_enabled`]. When core grows a signed
//! bit for it, that one function changes source and nothing
//! else moves. The operator pause and resume routes work
//! regardless of the switch: they are the playbook's one-step
//! operator action on an alert.
//!
//! Coverage honesty: a chain is monitored only when the node
//! has RPC endpoints for it and core pins a token for it
//! (Base and BSC, mainnet and testnet configurations). A
//! party (contract) wallet is covered when it is a project's
//! recipient (or an operator collector); the node keeps no
//! other registry of contract-wallet addresses. A token that
//! does not implement the blacklist read (a test token, say)
//! answers with a revert: the target's state stays unknown,
//! the last known state is kept, and nothing is treated as
//! clean or blacklisted on a failed read.

use std::collections::HashMap;
use std::time::Duration;

use serde_json::{json, Value};
use sweeproute_core::constants::pinned_token_for_chain;
use sweeproute_core::evm::{keccak256, parse_address, parse_bytes32, Address};
use tokio::sync::watch;
use uuid::Uuid;

use crate::config::settings;
use crate::db::{BlacklistTargetRecord, NodeDb};
use crate::rpc::{self, ChainRpcConfig};

#[cfg(test)]
mod tests;

/// Which issuer's blacklist interface a pinned token speaks.
/// Circle USDC: `isBlacklisted(address)`, events
/// `Blacklisted` / `UnBlacklisted`. Tether USD₮:
/// `isBlackListed(address)` (capital L), events
/// `AddedBlackList` / `RemovedBlackList`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenKind {
    CircleUsdc,
    TetherUsdt,
}

impl TokenKind {
    /// The interface follows the token, and the token is the
    /// core pin for the chain — never operator input.
    pub fn from_symbol(symbol: &str) -> Option<TokenKind> {
        match symbol {
            "USDC" => Some(TokenKind::CircleUsdc),
            "USDT" => Some(TokenKind::TetherUsdt),
            _ => None,
        }
    }

    fn state_signature(self) -> &'static str {
        match self {
            TokenKind::CircleUsdc => "isBlacklisted(address)",
            TokenKind::TetherUsdt => "isBlackListed(address)",
        }
    }

    fn added_signature(self) -> &'static str {
        match self {
            TokenKind::CircleUsdc => "Blacklisted(address)",
            TokenKind::TetherUsdt => "AddedBlackList(address)",
        }
    }

    fn removed_signature(self) -> &'static str {
        match self {
            TokenKind::CircleUsdc => "UnBlacklisted(address)",
            TokenKind::TetherUsdt => "RemovedBlackList(address)",
        }
    }

    /// The `eth_call` payload for the state read of one
    /// address: the 4-byte selector of the state function
    /// followed by the address as a 32-byte word.
    pub fn state_calldata(self, address: &Address) -> String {
        let hash = keccak256(self.state_signature().as_bytes());
        let mut data = Vec::with_capacity(36);
        data.extend_from_slice(&hash[..4]);
        data.extend_from_slice(&[0u8; 12]);
        data.extend_from_slice(address.as_slice());
        format!("0x{}", hex::encode(data))
    }

    /// The topic-0 of one of the token's events.
    pub fn event_topic(self, added: bool) -> String {
        let signature = if added {
            self.added_signature()
        } else {
            self.removed_signature()
        };
        format!("0x{}", hex::encode(keccak256(signature.as_bytes())))
    }
}

/// One blacklist event for one address, as parsed from a log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlacklistEvent {
    pub address: String,
    pub blacklisted: bool,
    pub block_number: u64,
    pub log_index: u64,
    pub tx_hash: String,
}

/// Parses one log of the token contract into a blacklist
/// event. Returns `None` for any other log: the topic-0 must
/// be one of the token's two blacklist events and topic-1 the
/// listed address. Removed (reorged-out) logs are kept but
/// flagged by the caller through `log.removed`.
pub fn parse_blacklist_log(kind: TokenKind, log: &Value) -> Option<BlacklistEvent> {
    let topics = log.get("topics")?.as_array()?;
    let topic0 = topics.first()?.as_str()?;
    let blacklisted = if topic0.eq_ignore_ascii_case(&kind.event_topic(true)) {
        true
    } else if topic0.eq_ignore_ascii_case(&kind.event_topic(false)) {
        false
    } else {
        return None;
    };
    let word = parse_bytes32(topics.get(1)?.as_str()?).ok()?;
    let address = format!("0x{}", hex::encode(&word[12..]));
    Some(BlacklistEvent {
        address,
        blacklisted,
        block_number: rpc::parse_hex_u64(log.get("blockNumber")?.as_str()?).ok()?,
        log_index: rpc::parse_hex_u64(log.get("logIndex")?.as_str()?).ok()?,
        tx_hash: log.get("transactionHash")?.as_str()?.to_string(),
    })
}

/// What one check of one target concluded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckOutcome {
    /// The state call answered (or an event in the window is
    /// the freshest evidence): the issuer's current answer.
    Known(bool),
    /// The state call failed and no event covers the target:
    /// keep the last known state, alert on nothing.
    Unknown,
}

/// The transition a check makes against the stored state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transition {
    /// No state change (or no conclusion): no alert, no audit.
    Unchanged,
    /// First sight of the target, not blacklisted.
    Recorded,
    /// The address entered the issuer blacklist.
    Detected,
    /// The address left the issuer blacklist.
    Cleared,
}

/// Pure transition rule. A detection is a move INTO the
/// blacklist from any earlier state (including never seen);
/// a clearing is a move OUT of it; an unknown check never
/// transitions anything.
pub fn transition(previous: Option<bool>, outcome: CheckOutcome) -> Transition {
    match outcome {
        CheckOutcome::Unknown => Transition::Unchanged,
        CheckOutcome::Known(true) if previous != Some(true) => Transition::Detected,
        CheckOutcome::Known(false) if previous == Some(true) => Transition::Cleared,
        CheckOutcome::Known(false) if previous.is_none() => Transition::Recorded,
        CheckOutcome::Known(_) => Transition::Unchanged,
    }
}

/// The new-invoice pause scope a target's detection implies:
/// a factory or platform-collector freeze endangers every
/// party on the chain (platform scope, the zero UUID), an
/// operator collector endangers that tenant, and a merchant
/// recipient or a deposit endangers that project.
pub fn pause_scope(target: &BlacklistTargetRecord) -> (&'static str, Uuid) {
    match target.target_kind.as_str() {
        "operator_collector" => ("tenant", target.tenant_id.unwrap_or_default()),
        "merchant_recipient" | "deposit" => ("project", target.project_id.unwrap_or_default()),
        _ => ("platform", Uuid::nil()),
    }
}

/// Target ordering for the one stored state row per address:
/// when one address serves several parties, the row carries
/// the widest-scope attribution.
fn target_priority(target: &BlacklistTargetRecord) -> u8 {
    match target.target_kind.as_str() {
        "factory" => 0,
        "platform_collector" => 1,
        "operator_collector" => 2,
        "merchant_recipient" => 3,
        _ => 4,
    }
}

/// The auto-pause switch, isolated in one function: today it
/// reads the central config key `BLACKLIST_AUTO_PAUSE`
/// (exact `true`, default OFF — see the module docs for why
/// the signed config cannot carry the bit yet); a future
/// signed-policy bit swaps this body only.
pub fn auto_pause_enabled() -> bool {
    settings().blacklist_auto_pause()
}

/// Runs the monitor until shutdown. One cycle per configured
/// chain every `BLACKLIST_CHECK_SECS`; a chain whose reads
/// fail logs and retries next cycle, never wedging the loop.
pub async fn run_blacklist_monitor_loop(
    db: NodeDb,
    chain_rpcs: HashMap<u64, ChainRpcConfig>,
    factories: HashMap<u64, Address>,
    mut shutdown_rx: watch::Receiver<bool>,
) {
    let http = reqwest::Client::new();
    let cfg = settings();
    let mut interval = tokio::time::interval(Duration::from_secs(cfg.blacklist_check_secs()));
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut cursors: HashMap<u64, u64> = HashMap::new();
    let mut chain_ids: Vec<u64> = chain_rpcs.keys().copied().collect();
    chain_ids.sort_unstable();
    loop {
        tokio::select! {
            _ = interval.tick() => {
                for chain_id in &chain_ids {
                    let Some(rpc_cfg) = chain_rpcs.get(chain_id) else {
                        continue;
                    };
                    if let Err(error) = check_chain_once(
                        &db, &http, rpc_cfg, *chain_id, &factories, &mut cursors,
                    )
                    .await
                    {
                        tracing::warn!(
                            chain_id,
                            error = %error,
                            "blacklist monitor cycle failed; retrying next cycle"
                        );
                    }
                }
            }
            changed = shutdown_rx.changed() => {
                if changed.is_err() || *shutdown_rx.borrow() {
                    break;
                }
            }
        }
    }
}

/// One check cycle for one chain: build the target set, scan
/// the window's blacklist events, state-check every target,
/// and apply the transitions (alert, audit, pause).
async fn check_chain_once(
    db: &NodeDb,
    http: &reqwest::Client,
    rpc_cfg: &ChainRpcConfig,
    chain_id: u64,
    factories: &HashMap<u64, Address>,
    cursors: &mut HashMap<u64, u64>,
) -> Result<(), String> {
    let Some((token_address, symbol, _decimals)) = pinned_token_for_chain(chain_id) else {
        return Ok(());
    };
    let Some(kind) = TokenKind::from_symbol(symbol) else {
        return Ok(());
    };
    let urls: &[String] = &rpc_cfg.rpc_urls;
    let token_lower = token_address.to_lowercase();
    let latest_result = rpc::call(http, urls, Some(chain_id), "eth_blockNumber", json!([]))
        .await
        .map_err(|e| e.to_string())?;
    let latest = rpc::parse_hex_u64(latest_result.as_str().unwrap_or_default())?;

    let targets = collect_targets(db, chain_id, factories).await?;
    if targets.is_empty() {
        cursors.insert(chain_id, latest);
        return Ok(());
    }
    let mut addresses: Vec<String> = targets.iter().map(|t| t.address.clone()).collect();
    addresses.sort();
    addresses.dedup();

    // Events first: they carry the detection evidence (block
    // and transaction). The cursor is in-memory; the first
    // cycle looks back the watcher's initial window, and the
    // state checks below correct anything older that was
    // missed. A failed scan never advances the cursor.
    let lookback = settings().watcher_initial_lookback_blocks();
    let from = cursors
        .get(&chain_id)
        .copied()
        .map_or_else(|| latest.saturating_sub(lookback), |c| c.saturating_add(1));
    let mut events: HashMap<String, BlacklistEvent> = HashMap::new();
    if from <= latest {
        match scan_events(
            http,
            urls,
            chain_id,
            token_address,
            kind,
            &addresses,
            from,
            latest,
            rpc_cfg.max_block_span,
        )
        .await
        {
            Ok(found) => {
                events = found;
                cursors.insert(chain_id, latest);
            }
            Err(error) => {
                tracing::warn!(
                    chain_id,
                    error = %error,
                    "blacklist event scan failed; state checks still run, cursor held"
                );
            }
        }
    }

    // Group the targets by address: one state row per address,
    // one pause/audit application per attribution.
    let mut by_address: HashMap<String, Vec<BlacklistTargetRecord>> = HashMap::new();
    for target in targets {
        by_address
            .entry(target.address.clone())
            .or_default()
            .push(target);
    }
    for address in &addresses {
        let Some(attributions) = by_address.get(address) else {
            continue;
        };
        let outcome = check_one(http, urls, chain_id, token_address, kind, address, &events).await;
        apply_outcome(
            db,
            chain_id,
            &token_lower,
            symbol,
            attributions,
            outcome,
            &events,
            latest,
        )
        .await?;
    }
    Ok(())
}

/// The full target set for one chain: configuration targets
/// (factory, platform collector), then the database targets
/// (operator collectors, merchant recipients, open deposits).
async fn collect_targets(
    db: &NodeDb,
    chain_id: u64,
    factories: &HashMap<u64, Address>,
) -> Result<Vec<BlacklistTargetRecord>, String> {
    let mut targets = Vec::new();
    if let Some(factory) = factories.get(&chain_id) {
        targets.push(BlacklistTargetRecord {
            address: format!("0x{}", hex::encode(factory.as_slice())),
            target_kind: "factory".to_string(),
            tenant_id: None,
            project_id: None,
        });
    }
    if let Some(collector) = settings().platform_collector(chain_id) {
        targets.push(BlacklistTargetRecord {
            address: collector.trim().to_lowercase(),
            target_kind: "platform_collector".to_string(),
            tenant_id: None,
            project_id: None,
        });
    }
    let mut operators = db
        .list_blacklist_operator_targets()
        .await
        .map_err(|e| e.to_string())?;
    targets.append(&mut operators);
    let mut merchants = db
        .list_blacklist_merchant_targets()
        .await
        .map_err(|e| e.to_string())?;
    targets.append(&mut merchants);
    let mut deposits = db
        .list_blacklist_deposit_targets(chain_id as i64)
        .await
        .map_err(|e| e.to_string())?;
    targets.append(&mut deposits);
    Ok(targets)
}

/// Scans the token's blacklist events for the target
/// addresses over [from, latest], in block spans the RPC
/// layer tolerates, keeping the freshest event per address.
async fn scan_events(
    http: &reqwest::Client,
    urls: &[String],
    chain_id: u64,
    token_address: &str,
    kind: TokenKind,
    addresses: &[String],
    from: u64,
    latest: u64,
    max_block_span: u64,
) -> Result<HashMap<String, BlacklistEvent>, String> {
    let mut span = max_block_span.max(1);
    let topics = [kind.event_topic(true), kind.event_topic(false)];
    let mut found: HashMap<String, BlacklistEvent> = HashMap::new();
    let mut start = from;
    while start <= latest {
        let end = start.saturating_add(span - 1).min(latest);
        let mut retry_window = false;
        for chunk in addresses.chunks(100) {
            let address_topics: Vec<String> =
                chunk.iter().map(|a| rpc::address_to_topic(a)).collect();
            let filter = json!([{
                "address": token_address,
                "fromBlock": format!("0x{start:x}"),
                "toBlock": format!("0x{end:x}"),
                "topics": [topics.to_vec(), address_topics],
            }]);
            let result = match rpc::call(http, urls, Some(chain_id), "eth_getLogs", filter).await {
                Ok(result) => result,
                Err(e) if e.is_too_large() && span > 1 => {
                    // The endpoint refused this window as too large
                    // (HTTP 413 / JSON-RPC -32005): halve the span and
                    // retry the same window start within this scan.
                    // The reduced span persists for the remaining
                    // windows, mirroring the sweeper's reconcile
                    // search. Re-running this window's chunks is
                    // harmless: `found` keeps the freshest event.
                    span = (span / 2).max(1);
                    retry_window = true;
                    break;
                }
                Err(e) => return Err(e.to_string()),
            };
            let Some(logs) = result.as_array() else {
                return Err("eth_getLogs returned a non-array result".to_string());
            };
            for log in logs {
                if log.get("removed").and_then(Value::as_bool) == Some(true) {
                    continue;
                }
                let Some(event) = parse_blacklist_log(kind, log) else {
                    continue;
                };
                let fresher = found
                    .get(&event.address)
                    .is_none_or(|old: &BlacklistEvent| {
                        (event.block_number, event.log_index) >= (old.block_number, old.log_index)
                    });
                if fresher {
                    found.insert(event.address.clone(), event);
                }
            }
        }
        if retry_window {
            continue;
        }
        start = end.saturating_add(1);
    }
    Ok(found)
}

/// One target's current state: the state call at the latest
/// block is the authority; a failed call (a token without the
/// read reverts) falls back to the window's event evidence,
/// and to Unknown when neither speaks.
async fn check_one(
    http: &reqwest::Client,
    urls: &[String],
    chain_id: u64,
    token_address: &str,
    kind: TokenKind,
    address: &str,
    events: &HashMap<String, BlacklistEvent>,
) -> CheckOutcome {
    let parsed = parse_address(address);
    let state = match parsed {
        Ok(parsed) => {
            let params =
                json!([{ "to": token_address, "data": kind.state_calldata(&parsed) }, "latest"]);
            match rpc::call(http, urls, Some(chain_id), "eth_call", params).await {
                Ok(result) => decode_state_word(&result),
                Err(_) => None,
            }
        }
        Err(_) => None,
    };
    match state {
        Some(blacklisted) => CheckOutcome::Known(blacklisted),
        None => match events.get(address) {
            Some(event) => CheckOutcome::Known(event.blacklisted),
            None => CheckOutcome::Unknown,
        },
    }
}

/// Decodes the state call's return word: the last byte is the
/// boolean. An empty or short return is no answer at all.
fn decode_state_word(result: &Value) -> Option<bool> {
    let hex_str = result.as_str()?.strip_prefix("0x")?;
    let bytes = hex::decode(hex_str).ok()?;
    bytes.last().map(|last| *last != 0)
}

/// Applies one address's outcome: stores the state row under
/// the widest-scope attribution, then, on a transition,
/// alerts, audits and pauses (or un-pauses) per attribution.
#[allow(clippy::too_many_arguments)]
async fn apply_outcome(
    db: &NodeDb,
    chain_id: u64,
    token_lower: &str,
    symbol: &str,
    attributions: &[BlacklistTargetRecord],
    outcome: CheckOutcome,
    events: &HashMap<String, BlacklistEvent>,
    latest: u64,
) -> Result<(), String> {
    let CheckOutcome::Known(current) = outcome else {
        return Ok(());
    };
    let mut sorted: Vec<BlacklistTargetRecord> = attributions.to_vec();
    sorted.sort_by_key(target_priority);
    let Some(primary) = sorted.first() else {
        return Ok(());
    };
    let address = primary.address.clone();
    let previous = db
        .get_blacklist_state(chain_id as i64, token_lower, &address)
        .await
        .map_err(|e| e.to_string())?
        .map(|row| row.blacklisted);
    let change = transition(previous, outcome);
    let event = events.get(&address);
    let (detected_block, detected_tx) = match (change, event) {
        (Transition::Detected, Some(event)) if event.blacklisted => (
            Some(event.block_number as i64),
            Some(event.tx_hash.as_str()),
        ),
        (Transition::Detected, _) => (Some(latest as i64), None),
        _ => (None, None),
    };
    db.upsert_blacklist_state(
        chain_id as i64,
        token_lower,
        primary,
        current,
        detected_block,
        detected_tx,
        latest as i64,
    )
    .await
    .map_err(|e| e.to_string())?;
    if change == Transition::Detected {
        on_detected(
            db,
            chain_id,
            token_lower,
            symbol,
            &sorted,
            detected_block,
            detected_tx,
        )
        .await?;
    } else if change == Transition::Cleared {
        on_cleared(db, chain_id, token_lower, symbol, &sorted).await?;
    }
    Ok(())
}

/// A detection: alert through the node's alert path (the
/// structured `ALERT:` log line, the same shape the alerts
/// worker emits), one audit row per attribution, and — only
/// with the auto-pause switch on — the party pause.
async fn on_detected(
    db: &NodeDb,
    chain_id: u64,
    token_lower: &str,
    symbol: &str,
    attributions: &[BlacklistTargetRecord],
    detected_block: Option<i64>,
    detected_tx: Option<&str>,
) -> Result<(), String> {
    let auto_pause = auto_pause_enabled();
    for target in attributions {
        tracing::warn!(
            kind = "issuer_blacklist",
            severity = "critical",
            chain_id,
            token = symbol,
            address = %target.address,
            target_kind = %target.target_kind,
            auto_pause,
            "ALERT: address entered the issuer blacklist"
        );
        let (scope_kind, scope_id) = pause_scope(target);
        let reason = format!(
            "issuer blacklist detection: {} on chain {chain_id}",
            target.address
        );
        if auto_pause {
            db.set_blacklist_pause(chain_id as i64, scope_kind, scope_id, "monitor", &reason)
                .await
                .map_err(|e| e.to_string())?;
        }
        let details = json!({
            "chainId": chain_id,
            "token": token_lower,
            "tokenSymbol": symbol,
            "address": target.address,
            "targetKind": target.target_kind,
            "block": detected_block,
            "tx": detected_tx,
            "autoPaused": auto_pause,
            "pauseScope": scope_kind,
        });
        write_audit(db, target, "blacklist.detected", details).await?;
    }
    Ok(())
}

/// A clearing: the mirror alert and audit, and the monitor
/// lifts only its own pauses — an operator's deliberate pause
/// is never lifted by the monitor.
async fn on_cleared(
    db: &NodeDb,
    chain_id: u64,
    token_lower: &str,
    symbol: &str,
    attributions: &[BlacklistTargetRecord],
) -> Result<(), String> {
    for target in attributions {
        tracing::info!(
            kind = "issuer_blacklist_cleared",
            chain_id,
            token = symbol,
            address = %target.address,
            target_kind = %target.target_kind,
            "issuer blacklist cleared for address"
        );
        let (scope_kind, scope_id) = pause_scope(target);
        db.clear_blacklist_pause(chain_id as i64, scope_kind, scope_id, "monitor")
            .await
            .map_err(|e| e.to_string())?;
        let details = json!({
            "chainId": chain_id,
            "token": token_lower,
            "tokenSymbol": symbol,
            "address": target.address,
            "targetKind": target.target_kind,
        });
        write_audit(db, target, "blacklist.cleared", details).await?;
    }
    Ok(())
}

/// Audit rows attribute to the party's tenant when the target
/// has one; platform targets (factory, platform collector)
/// write the detached platform row.
async fn write_audit(
    db: &NodeDb,
    target: &BlacklistTargetRecord,
    action: &str,
    details: Value,
) -> Result<(), String> {
    match target.tenant_id {
        Some(tenant_id) => db
            .write_audit(tenant_id, None, action, details)
            .await
            .map_err(|e| e.to_string()),
        None => db
            .write_audit_detached(None, action, details)
            .await
            .map_err(|e| e.to_string()),
    }
}
