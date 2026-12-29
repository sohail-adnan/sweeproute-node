use super::*;

fn upi_entry() -> WalletEntry {
    WalletEntry {
        id: "upi-main".into(),
        kind: WalletKind::Fiat { rail: Rail::Upi },
        identifier: "operator@okbank".into(),
        currency: "INR".into(),
        status: WalletStatus::Active,
        verification: Verification::None,
        limit_minor: None,
        balance_reporting_enabled: false,
        policy_epoch: 0,
    }
}

fn fee_wallet_entry() -> WalletEntry {
    WalletEntry {
        id: "fee-base".into(),
        kind: WalletKind::Stablecoin {
            role: StablecoinRole::FeeWallet,
            chain: ChainKind::Base,
        },
        identifier: "0x1111111111111111111111111111111111111111".into(),
        currency: "USDC".into(),
        status: WalletStatus::Active,
        verification: Verification::None,
        limit_minor: None,
        balance_reporting_enabled: false,
        policy_epoch: 0,
    }
}

fn activate(reg: &mut WalletRegistry, id: &str) {
    reg.set_verification(
        "operator-1",
        id,
        Verification::Attestation {
            by: "operator-1".into(),
            at: 10,
        },
        10,
    )
    .expect("attest");
    reg.set_status("operator-1", id, WalletStatus::Verified, 11)
        .expect("verify");
    reg.set_status("operator-1", id, WalletStatus::Active, 12)
        .expect("activate");
}

#[test]
fn register_forces_unverified_and_audits_actor() {
    let mut reg = WalletRegistry::new();
    reg.register("operator-1", upi_entry(), 1)
        .expect("register");
    let entry = reg.wallet("upi-main").expect("present");
    assert_eq!(entry.status, WalletStatus::Unverified);
    assert_eq!(reg.audit().len(), 1);
    assert_eq!(reg.audit()[0].actor, "operator-1");
    assert_eq!(reg.audit()[0].action, "wallet.register");
    assert_eq!(
        reg.register("operator-1", upi_entry(), 2),
        Err(RegistryError::Duplicate("upi-main".into()))
    );
}

#[test]
fn attestation_is_never_labelled_bank_verified() {
    let mut reg = WalletRegistry::new();
    reg.register("operator-1", upi_entry(), 1)
        .expect("register");
    reg.set_verification(
        "operator-1",
        "upi-main",
        Verification::Attestation {
            by: "operator-1".into(),
            at: 2,
        },
        2,
    )
    .expect("attest");
    assert_eq!(
        reg.wallet("upi-main")
            .expect("present")
            .verification
            .label(),
        "attested"
    );
    // Bank verification without an evidence reference is refused.
    assert!(reg
        .set_verification(
            "operator-1",
            "upi-main",
            Verification::BankEvidence {
                evidence_ref: " ".into(),
                at: 3,
            },
            3,
        )
        .is_err());
    reg.set_verification(
        "operator-1",
        "upi-main",
        Verification::BankEvidence {
            evidence_ref: "bank-letter-2026-12-29".into(),
            at: 4,
        },
        4,
    )
    .expect("bank evidence");
    assert_eq!(
        reg.wallet("upi-main")
            .expect("present")
            .verification
            .label(),
        "bankVerified"
    );
}

#[test]
fn status_transitions_are_enforced() {
    let mut reg = WalletRegistry::new();
    reg.register("operator-1", upi_entry(), 1)
        .expect("register");
    // Unverified cannot jump straight to active, and cannot be
    // marked verified with no evidence at all.
    assert!(reg
        .set_status("operator-1", "upi-main", WalletStatus::Active, 2)
        .is_err());
    assert_eq!(
        reg.set_status("operator-1", "upi-main", WalletStatus::Verified, 2),
        Err(RegistryError::Unverified)
    );
    activate(&mut reg, "upi-main");
    assert_eq!(
        reg.wallet("upi-main").expect("present").status,
        WalletStatus::Active
    );
    assert!(reg.check_payment("upi-main", 500).is_ok());
}

#[test]
fn secret_shaped_identifier_is_refused() {
    let mut reg = WalletRegistry::new();
    let mut entry = fee_wallet_entry();
    entry.identifier = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef".into();
    assert_eq!(
        reg.register("operator-1", entry, 1),
        Err(RegistryError::SecretLikeIdentifier)
    );
    // Malformed identifiers fail per rail.
    let mut bad_upi = upi_entry();
    bad_upi.identifier = "no-at-sign".into();
    assert!(reg.register("operator-1", bad_upi, 1).is_err());
    let mut bad_iban = upi_entry();
    bad_iban.id = "iban-1".into();
    bad_iban.kind = WalletKind::Fiat { rail: Rail::Iban };
    bad_iban.identifier = "DE89".into();
    assert!(reg.register("operator-1", bad_iban, 1).is_err());
}

#[test]
fn fee_wallet_is_read_through_the_registry_view() {
    let mut reg = WalletRegistry::new();
    reg.register("operator-1", fee_wallet_entry(), 1)
        .expect("register");
    {
        let view: &dyn WalletRegistryView = &reg;
        let fee = view.fee_wallet().expect("fee wallet");
        assert_eq!(fee.id, "fee-base");
        assert_eq!(fee.identifier, "0x1111111111111111111111111111111111111111");
        // Not yet active: the ledger view refuses payment checks.
        assert!(view.check_payment("fee-base", 100).is_err());
    }
    activate(&mut reg, "fee-base");
    let view: &dyn WalletRegistryView = &reg;
    assert!(view.check_payment("fee-base", 100).is_ok());
}

#[test]
fn signed_policy_sets_limit_and_pause_with_monotonic_epoch() {
    let mut reg = WalletRegistry::new();
    reg.register("operator-1", fee_wallet_entry(), 1)
        .expect("register");
    activate(&mut reg, "fee-base");
    let policy = SignedWalletPolicy {
        wallet_id: "fee-base".into(),
        limit_minor: Some(1_000),
        paused: true,
        epoch: 7,
    };
    reg.apply_signed_policy(&policy, 20).expect("apply");
    let entry = reg.wallet("fee-base").expect("present");
    assert_eq!(entry.status, WalletStatus::Paused);
    assert_eq!(entry.limit_minor, Some(1_000));
    assert_eq!(
        reg.check_payment("fee-base", 10),
        Err(RegistryError::Paused("fee-base".into()))
    );
    // A replayed or older epoch cannot unpause or change limits.
    let replay = SignedWalletPolicy {
        paused: false,
        epoch: 7,
        ..policy.clone()
    };
    assert_eq!(
        reg.apply_signed_policy(&replay, 21),
        Err(RegistryError::StalePolicyEpoch {
            applied: 7,
            received: 7
        })
    );
    // A newer epoch unpauses back to active and the limit binds.
    reg.apply_signed_policy(
        &SignedWalletPolicy {
            wallet_id: "fee-base".into(),
            limit_minor: Some(1_000),
            paused: false,
            epoch: 8,
        },
        22,
    )
    .expect("unpause");
    assert!(reg.check_payment("fee-base", 1_000).is_ok());
    assert_eq!(
        reg.check_payment("fee-base", 1_001),
        Err(RegistryError::LimitExceeded {
            limit_minor: 1_000,
            amount_minor: 1_001
        })
    );
    let policy_audit = reg
        .audit()
        .iter()
        .filter(|a| a.action == "wallet.policy")
        .collect::<Vec<_>>();
    assert_eq!(policy_audit.len(), 2);
    assert!(policy_audit.iter().all(|a| a.actor == "signed-config"));
}

#[test]
fn signed_policy_cannot_activate_unverified_wallet() {
    let mut reg = WalletRegistry::new();
    reg.register("operator-1", upi_entry(), 1)
        .expect("register");
    reg.apply_signed_policy(
        &SignedWalletPolicy {
            wallet_id: "upi-main".into(),
            limit_minor: None,
            paused: false,
            epoch: 1,
        },
        2,
    )
    .expect("apply");
    assert_eq!(
        reg.wallet("upi-main").expect("present").status,
        WalletStatus::Unverified
    );
}

#[test]
fn every_supported_rail_and_chain_registers() {
    let mut reg = WalletRegistry::new();
    for (i, rail) in [
        Rail::Pix,
        Rail::PromptPay,
        Rail::VietQr,
        Rail::PayNow,
        Rail::DuitNow,
        Rail::QrPh,
        Rail::Qris,
    ]
    .iter()
    .enumerate()
    {
        let mut entry = upi_entry();
        entry.id = format!("fiat-{i}");
        entry.kind = WalletKind::Fiat { rail: *rail };
        entry.identifier = format!("qr-id-{i}");
        reg.register("operator-1", entry, 1).expect("register rail");
    }
    let mut btc = fee_wallet_entry();
    btc.id = "btc-1".into();
    btc.kind = WalletKind::Stablecoin {
        role: StablecoinRole::ChainWallet,
        chain: ChainKind::Bitcoin,
    };
    btc.identifier = "bc1qxy2kgdygjrsqtzq2n0yrf2493p83kkfjhx0wlh".into();
    reg.register("operator-1", btc, 1).expect("register btc");
    assert_eq!(reg.entries().count(), 8);
}

#[test]
fn signed_policy_wire_shape_has_no_secret_fields() {
    let policy = SignedWalletPolicy {
        wallet_id: "fee-base".into(),
        limit_minor: Some(5),
        paused: false,
        epoch: 3,
    };
    let json = serde_json::to_string(&policy).expect("serialize");
    assert_eq!(
        json,
        "{\"walletId\":\"fee-base\",\"limitMinor\":5,\"paused\":false,\"epoch\":3}"
    );
    // Unknown fields (for example a smuggled secret) are rejected.
    let forged = "{\"walletId\":\"fee-base\",\"limitMinor\":5,\"paused\":false,\"epoch\":3,\"privateKey\":\"x\"}";
    assert!(serde_json::from_str::<SignedWalletPolicy>(forged).is_err());
    let forged_entry = "{\"id\":\"x\",\"kind\":{\"kind\":\"fiat\",\"rail\":\"upi\"},\"identifier\":\"a@b\",\"currency\":\"INR\",\"status\":\"unverified\",\"verification\":{\"evidence\":\"none\"},\"limitMinor\":null,\"balanceReportingEnabled\":false,\"policyEpoch\":0,\"seedPhrase\":\"x\"}";
    assert!(serde_json::from_str::<WalletEntry>(forged_entry).is_err());
}
