//! Pure unit tests for the blacklist monitor's encodings and
//! decision rules. No chain, no database: the calldata and
//! topic construction, the log parsing, the transition rule
//! and the pause scopes. The DB-backed behaviour is proven in
//! `crate::api::blacklist_tests`.

use serde_json::json;
use sweeproute_core::evm::{keccak256, parse_address};
use uuid::Uuid;

use super::{parse_blacklist_log, pause_scope, transition, CheckOutcome, TokenKind, Transition};
use crate::db::BlacklistTargetRecord;

fn sample_address() -> sweeproute_core::evm::Address {
    parse_address("0x1111111111111111111111111111111111111111").expect("fixed test address parses")
}

fn target(kind: &str, tenant: Option<Uuid>, project: Option<Uuid>) -> BlacklistTargetRecord {
    BlacklistTargetRecord {
        address: "0x1111111111111111111111111111111111111111".to_string(),
        target_kind: kind.to_string(),
        tenant_id: tenant,
        project_id: project,
    }
}

#[test]
fn c33_usdc_and_usdt_speak_different_interfaces() {
    // The two issuers' spellings differ (Tether capitalises
    // the L in isBlackListed); mixing them up would make every
    // state call revert and the monitor silently blind.
    let usdc = TokenKind::from_symbol("USDC");
    let usdt = TokenKind::from_symbol("USDT");
    assert_eq!(usdc, Some(TokenKind::CircleUsdc));
    assert_eq!(usdt, Some(TokenKind::TetherUsdt));
    assert_eq!(TokenKind::from_symbol("DAI"), None);
    assert_ne!(
        TokenKind::CircleUsdc.state_calldata(&sample_address()),
        TokenKind::TetherUsdt.state_calldata(&sample_address())
    );
    assert_ne!(
        TokenKind::CircleUsdc.event_topic(true),
        TokenKind::TetherUsdt.event_topic(true)
    );
}

#[test]
fn c33_state_calldata_is_selector_plus_padded_address() {
    let address = sample_address();
    for kind in [TokenKind::CircleUsdc, TokenKind::TetherUsdt] {
        let data = kind.state_calldata(&address);
        let bytes = hex::decode(data.strip_prefix("0x").unwrap_or_default()).unwrap_or_default();
        assert_eq!(bytes.len(), 36);
        let signature = match kind {
            TokenKind::CircleUsdc => "isBlacklisted(address)",
            TokenKind::TetherUsdt => "isBlackListed(address)",
        };
        let hash = keccak256(signature.as_bytes());
        assert_eq!(&bytes[..4], &hash[..4]);
        assert!(bytes[4..16].iter().all(|b| *b == 0));
        assert_eq!(&bytes[16..], address.as_slice());
    }
}

#[test]
fn c33_event_topics_are_the_signature_hashes() {
    let cases = [
        (TokenKind::CircleUsdc, true, "Blacklisted(address)"),
        (TokenKind::CircleUsdc, false, "UnBlacklisted(address)"),
        (TokenKind::TetherUsdt, true, "AddedBlackList(address)"),
        (TokenKind::TetherUsdt, false, "RemovedBlackList(address)"),
    ];
    for (kind, added, signature) in cases {
        let expected = format!("0x{}", hex::encode(keccak256(signature.as_bytes())));
        assert_eq!(kind.event_topic(added), expected);
    }
}

#[test]
fn c33_log_parsing_reads_the_listed_address() {
    let kind = TokenKind::TetherUsdt;
    let address_topic = format!(
        "0x{}",
        hex::encode(
            [0u8; 12]
                .into_iter()
                .chain([0x22u8; 20])
                .collect::<Vec<u8>>()
        )
    );
    let log = json!({
        "topics": [kind.event_topic(true), address_topic],
        "blockNumber": "0x2a",
        "logIndex": "0x3",
        "transactionHash": "0xabc",
    });
    let event = parse_blacklist_log(kind, &log);
    assert!(event.is_some());
    if let Some(event) = event {
        assert!(event.blacklisted);
        assert_eq!(event.address, "0x2222222222222222222222222222222222222222");
        assert_eq!(event.block_number, 42);
        assert_eq!(event.log_index, 3);
        assert_eq!(event.tx_hash, "0xabc");
    }
    // The other issuer's event on the same token is not ours.
    let foreign = json!({
        "topics": [TokenKind::CircleUsdc.event_topic(true), address_topic],
        "blockNumber": "0x2a",
        "logIndex": "0x3",
        "transactionHash": "0xabc",
    });
    assert!(parse_blacklist_log(kind, &foreign).is_none());
    // A removal event parses as not blacklisted.
    let removed = json!({
        "topics": [kind.event_topic(false), address_topic],
        "blockNumber": "0x2b",
        "logIndex": "0x0",
        "transactionHash": "0xdef",
    });
    assert_eq!(
        parse_blacklist_log(kind, &removed).map(|e| e.blacklisted),
        Some(false)
    );
}

#[test]
fn c33_transition_rule_alerts_only_on_moves() {
    use CheckOutcome::{Known, Unknown};
    assert_eq!(transition(None, Known(true)), Transition::Detected);
    assert_eq!(transition(Some(false), Known(true)), Transition::Detected);
    assert_eq!(transition(Some(true), Known(true)), Transition::Unchanged);
    assert_eq!(transition(Some(true), Known(false)), Transition::Cleared);
    assert_eq!(transition(Some(false), Known(false)), Transition::Unchanged);
    assert_eq!(transition(None, Known(false)), Transition::Recorded);
    // An unknown check never transitions anything, in either
    // direction: a failed read is not evidence of anything.
    assert_eq!(transition(Some(true), Unknown), Transition::Unchanged);
    assert_eq!(transition(Some(false), Unknown), Transition::Unchanged);
    assert_eq!(transition(None, Unknown), Transition::Unchanged);
}

#[test]
fn c33_pause_scopes_follow_the_party() {
    let tenant = Uuid::from_u128(7);
    let project = Uuid::from_u128(9);
    assert_eq!(
        pause_scope(&target("factory", None, None)),
        ("platform", Uuid::nil())
    );
    assert_eq!(
        pause_scope(&target("platform_collector", None, None)),
        ("platform", Uuid::nil())
    );
    assert_eq!(
        pause_scope(&target("operator_collector", Some(tenant), None)),
        ("tenant", tenant)
    );
    assert_eq!(
        pause_scope(&target("merchant_recipient", Some(tenant), Some(project))),
        ("project", project)
    );
    assert_eq!(
        pause_scope(&target("deposit", Some(tenant), Some(project))),
        ("project", project)
    );
}
