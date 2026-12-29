//! Tests for the TLS/ACME boundary. Network issuance is exercised
//! against the staging CA by operators, not in CI; these tests pin
//! the pure rules and the secret-redaction contract.

use super::*;

#[test]
fn allowlist_exact_match_only_by_default() {
    let allow = DomainAllowlist::new(vec!["example.com".to_string()]);
    assert!(allow.is_allowed("example.com"));
    assert!(!allow.is_allowed("sub.example.com"));
    assert!(!allow.is_allowed("*.example.com"));
    assert!(!allow.is_allowed("other.com"));
}

#[test]
fn allowlist_wildcards_only_when_enabled() {
    let allow = DomainAllowlist::with_wildcards(vec!["*.example.com".to_string()]);
    assert!(allow.is_allowed("node.example.com"));
    assert!(!allow.is_allowed("example.com"));
    assert!(!allow.is_allowed("example.com.evil.com"));
}

#[test]
fn production_requires_explicit_opt_in() {
    let refused = TlsConfig::new_production(vec!["example.com".to_string()], false);
    assert!(matches!(refused, Err(TlsAcmeError::ProductionNotEnabled)));
    let ok = TlsConfig::new_production(vec!["example.com".to_string()], true)
        .expect("opt-in must allow production config");
    assert_eq!(ok.ca_url, PRODUCTION_CA_URL);
    assert!(ok.strict_mode);
}

#[test]
fn testnet_config_uses_staging() {
    let cfg = TlsConfig::new_testnet(vec!["example.com".to_string()]);
    assert_eq!(cfg.ca_url, STAGING_CA_URL);
    assert!(cfg.validate_domain("example.com").is_ok());
    assert!(matches!(
        cfg.validate_domain("nope.example"),
        Err(TlsAcmeError::InvalidDomain(_))
    ));
}

#[test]
fn credentials_blob_debug_is_redacted() {
    let blob = AcmeCredentialsBlob::from_secret_store("SECRET-KEY-MATERIAL".to_string());
    let shown = format!("{blob:?}");
    assert!(
        !shown.contains("SECRET-KEY-MATERIAL"),
        "debug leaked: {shown}"
    );
    assert_eq!(blob.expose_for_secret_store(), "SECRET-KEY-MATERIAL");
}

#[test]
fn account_state_holds_reference_not_key() {
    let state = AcmeAccountState {
        account_url: "https://ca.example/acct/1".to_string(),
        credentials_secret_ref: "secret://file/acme-account".to_string(),
        contacts: vec!["mailto:ops@example.com".to_string()],
    };
    let shown = format!("{state:?}");
    assert!(shown.contains("secret://file/acme-account"));
}

#[test]
fn renewal_margin_is_thirty_days() {
    let now = 1_700_000_000u64;
    assert!(!renewal_due(now, now + 31 * 86_400));
    assert!(renewal_due(now, now + 29 * 86_400));
    assert!(renewal_due(now, now - 1));
}

#[test]
fn challenge_route_round_trips_tokens() {
    let route = ChallengeRoute::new();
    route.register_token("tok".to_string(), "tok.thumbprint".to_string());
    assert_eq!(
        route.token_response("tok"),
        Some("tok.thumbprint".to_string())
    );
    assert_eq!(route.token_response("missing"), None);
}

#[test]
fn server_config_refuses_garbage_and_missing_key() {
    assert!(matches!(
        build_server_config(b"not pem", b"not pem"),
        Err(TlsAcmeError::InvalidMaterial(_))
    ));
    assert!(matches!(
        build_server_config(b"", b""),
        Err(TlsAcmeError::InvalidMaterial(_))
    ));
}
