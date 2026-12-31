use super::*;

fn upi_entry() -> WalletEntry {
    WalletEntry {
        id: "upi-main".into(),
        scope: WalletScope::node_operator(),
        kind: WalletKind::Fiat { rail: Rail::Upi },
        identifier: "operator@okbank".into(),
        currency: "INR".into(),
        status: WalletStatus::Active,
        verification: Verification::None,
        limit_minor: None,
        allowance_cap_minor: None,
        allowance_remaining_minor: None,
        allowance_reporting_enabled: false,
        fee_sweep_threshold_minor: None,
        fee_sweep_hard_cap_minor: None,
        policy_epoch: 0,
    }
}

fn main_wallet_entry() -> WalletEntry {
    WalletEntry {
        id: "main-base".into(),
        scope: WalletScope::node_operator(),
        kind: WalletKind::Stablecoin {
            chain: ChainKind::Base,
        },
        identifier: "0x1111111111111111111111111111111111111111".into(),
        currency: "USDC".into(),
        status: WalletStatus::Active,
        verification: Verification::None,
        limit_minor: None,
        allowance_cap_minor: None,
        allowance_remaining_minor: None,
        allowance_reporting_enabled: false,
        fee_sweep_threshold_minor: None,
        fee_sweep_hard_cap_minor: None,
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
    let mut entry = main_wallet_entry();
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
fn main_wallet_is_read_through_the_registry_view() {
    let mut reg = WalletRegistry::new();
    reg.register("operator-1", main_wallet_entry(), 1)
        .expect("register");
    {
        let view: &dyn WalletRegistryView = &reg;
        let main = view
            .main_wallet(None, ChainKind::Base)
            .expect("main wallet");
        assert_eq!(main.id, "main-base");
        assert_eq!(
            main.identifier,
            "0x1111111111111111111111111111111111111111"
        );
        // Not yet active: the ledger view refuses payment checks.
        assert!(view.check_payment("main-base", 100).is_err());
        // No merchant main wallet exists yet.
        assert!(view
            .main_wallet(Some("merchant-a"), ChainKind::Base)
            .is_none());
    }
    activate(&mut reg, "main-base");
    let view: &dyn WalletRegistryView = &reg;
    assert!(view.check_payment("main-base", 100).is_ok());
}

#[test]
fn allowance_pull_never_exceeds_remaining_and_is_ledgered() {
    let mut reg = WalletRegistry::new();
    reg.register("operator-1", main_wallet_entry(), 1)
        .expect("register");
    activate(&mut reg, "main-base");
    // No allowance yet: pulls are refused and new fiat invoices
    // may not be created.
    assert!(!reg.may_create_fiat_invoice("main-base"));
    assert_eq!(
        reg.pull_fee(
            "operator-1",
            "main-base",
            10,
            "operator",
            None,
            None,
            None,
            20
        ),
        Err(RegistryError::NoAllowance("main-base".into()))
    );
    reg.approve_allowance("operator-1", "main-base", 1_000, 21)
        .expect("approve");
    let entry = reg.wallet("main-base").expect("present");
    assert_eq!(entry.allowance_cap_minor, Some(1_000));
    assert_eq!(entry.allowance_remaining_minor, Some(1_000));
    assert!(reg.may_create_fiat_invoice("main-base"));
    // A merchant fiat fee pulls from the OPERATOR's main wallet,
    // naming payer, merchant and invoice, at the stored FX rate.
    let fx = StoredFxRate {
        provider: "fx-provider".into(),
        rate_date: "2026-12-29".into(),
        fetched_at: 100,
        rate: "83.25".into(),
    };
    let pull = reg
        .pull_fee(
            "operator-1",
            "main-base",
            400,
            "operator",
            Some("merchant-a".into()),
            Some("inv-1".into()),
            Some(fx.clone()),
            22,
        )
        .expect("pull");
    assert_eq!(pull.merchant_id.as_deref(), Some("merchant-a"));
    assert_eq!(pull.invoice_id.as_deref(), Some("inv-1"));
    assert_eq!(pull.fx, Some(fx));
    assert_eq!(reg.fee_pulls().len(), 1);
    assert_eq!(
        reg.wallet("main-base")
            .expect("present")
            .allowance_remaining_minor,
        Some(600)
    );
    // A pull above the remaining allowance is refused whole.
    assert_eq!(
        reg.pull_fee(
            "operator-1",
            "main-base",
            601,
            "operator",
            None,
            None,
            None,
            23
        ),
        Err(RegistryError::AllowanceExhausted {
            remaining_minor: 600,
            amount_minor: 601
        })
    );
    // Draining to zero pauses new fiat invoices; a fresh approval
    // (the owner's top-up) restores them.
    reg.pull_fee(
        "operator-1",
        "main-base",
        600,
        "operator",
        None,
        None,
        None,
        24,
    )
    .expect("drain");
    assert!(!reg.may_create_fiat_invoice("main-base"));
    reg.approve_allowance("operator-1", "main-base", 500, 25)
        .expect("top up approval");
    assert!(reg.may_create_fiat_invoice("main-base"));
    assert_eq!(reg.fee_pulls().len(), 2);
}

#[test]
fn one_main_wallet_per_party_per_chain() {
    let mut reg = WalletRegistry::new();
    reg.register("operator-1", main_wallet_entry(), 1)
        .expect("first");
    let mut second = main_wallet_entry();
    second.id = "main-base-2".into();
    second.identifier = "0x2222222222222222222222222222222222222222".into();
    assert!(reg.register("operator-1", second, 2).is_err());
    // A merchant's own main wallet on the same chain is a
    // different party, so it registers fine.
    let mut merchant_main = main_wallet_entry();
    merchant_main.id = "m-a-main".into();
    merchant_main.scope = WalletScope::Merchant {
        merchant_id: "merchant-a".into(),
        tenant_id: None,
    };
    reg.register("merchant-a", merchant_main, 3)
        .expect("merchant main wallet");
    let view: &dyn WalletRegistryView = &reg;
    assert_eq!(
        view.main_wallet(Some("merchant-a"), ChainKind::Base)
            .expect("merchant main")
            .id,
        "m-a-main"
    );
}

#[test]
fn signed_policy_sets_limit_and_pause_with_monotonic_epoch() {
    let mut reg = WalletRegistry::new();
    reg.register("operator-1", main_wallet_entry(), 1)
        .expect("register");
    activate(&mut reg, "main-base");
    let policy = SignedWalletPolicy {
        wallet_id: "main-base".into(),
        merchant_id: None,
        limit_minor: Some(1_000),
        paused: true,
        epoch: 7,
        fee_sweep_threshold_minor: None,
        fee_sweep_hard_cap_minor: None,
    };
    reg.apply_signed_policy(&policy, 20).expect("apply");
    let entry = reg.wallet("main-base").expect("present");
    assert_eq!(entry.status, WalletStatus::Paused);
    assert_eq!(entry.limit_minor, Some(1_000));
    assert_eq!(
        reg.check_payment("main-base", 10),
        Err(RegistryError::Paused("main-base".into()))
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
            wallet_id: "main-base".into(),
            merchant_id: None,
            limit_minor: Some(1_000),
            paused: false,
            epoch: 8,
            fee_sweep_threshold_minor: None,
            fee_sweep_hard_cap_minor: None,
        },
        22,
    )
    .expect("unpause");
    assert!(reg.check_payment("main-base", 1_000).is_ok());
    assert_eq!(
        reg.check_payment("main-base", 1_001),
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
            merchant_id: None,
            limit_minor: None,
            paused: false,
            epoch: 1,
            fee_sweep_threshold_minor: None,
            fee_sweep_hard_cap_minor: None,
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
    let mut btc = main_wallet_entry();
    btc.id = "btc-1".into();
    btc.kind = WalletKind::Stablecoin {
        chain: ChainKind::Bitcoin,
    };
    btc.identifier = "bc1qxy2kgdygjrsqtzq2n0yrf2493p83kkfjhx0wlh".into();
    reg.register("operator-1", btc, 1).expect("register btc");
    assert_eq!(reg.entries().count(), 8);
}

#[test]
fn signed_policy_wire_shape_has_no_secret_fields() {
    let policy = SignedWalletPolicy {
        wallet_id: "main-base".into(),
        merchant_id: None,
        limit_minor: Some(5),
        paused: false,
        epoch: 3,
        fee_sweep_threshold_minor: None,
        fee_sweep_hard_cap_minor: None,
    };
    let json = serde_json::to_string(&policy).expect("serialize");
    assert_eq!(
        json,
        "{\"walletId\":\"main-base\",\"limitMinor\":5,\"paused\":false,\"epoch\":3}"
    );
    // Unknown fields (for example a smuggled secret) are rejected.
    let forged = "{\"walletId\":\"main-base\",\"limitMinor\":5,\"paused\":false,\"epoch\":3,\"privateKey\":\"x\"}";
    assert!(serde_json::from_str::<SignedWalletPolicy>(forged).is_err());
    let forged_entry = "{\"id\":\"x\",\"scope\":{\"scope\":\"operator\"},\"kind\":{\"kind\":\"fiat\",\"rail\":\"upi\"},\"identifier\":\"a@b\",\"currency\":\"INR\",\"status\":\"unverified\",\"verification\":{\"evidence\":\"none\"},\"limitMinor\":null,\"allowanceCapMinor\":null,\"allowanceRemainingMinor\":null,\"allowanceReportingEnabled\":false,\"policyEpoch\":0,\"seedPhrase\":\"x\"}";
    assert!(serde_json::from_str::<WalletEntry>(forged_entry).is_err());
}

fn merchant_upi(id: &str, merchant: &str) -> WalletEntry {
    let mut entry = upi_entry();
    entry.id = id.into();
    entry.scope = WalletScope::Merchant {
        merchant_id: merchant.into(),
        tenant_id: None,
    };
    entry
}

#[test]
fn merchant_scope_entries_are_isolated_per_merchant() {
    let mut reg = WalletRegistry::new();
    reg.register("merchant-a", merchant_upi("m-a-upi", "merchant-a"), 1)
        .expect("register a");
    reg.register("merchant-b", merchant_upi("m-b-upi", "merchant-b"), 1)
        .expect("register b");
    let scope_a = WalletScope::Merchant {
        merchant_id: "merchant-a".into(),
        tenant_id: None,
    };
    let scope_b = WalletScope::Merchant {
        merchant_id: "merchant-b".into(),
        tenant_id: None,
    };
    // Each merchant sees only its own entries.
    assert!(reg.wallet_scoped(&scope_a, "m-a-upi").is_some());
    assert!(reg.wallet_scoped(&scope_a, "m-b-upi").is_none());
    assert_eq!(reg.entries_scoped(&scope_a).count(), 1);
    assert_eq!(reg.entries_scoped(&WalletScope::node_operator()).count(), 2);
    // A merchant cannot change another merchant's wallet.
    assert_eq!(
        reg.set_status_scoped("merchant-b", &scope_b, "m-a-upi", WalletStatus::Verified, 2),
        Err(RegistryError::ScopeDenied("m-a-upi".into()))
    );
    // Its own wallet follows the same status rules.
    reg.set_verification(
        "merchant-a",
        "m-a-upi",
        Verification::Attestation {
            by: "merchant-a".into(),
            at: 2,
        },
        2,
    )
    .expect("attest");
    reg.set_status_scoped("merchant-a", &scope_a, "m-a-upi", WalletStatus::Verified, 3)
        .expect("own verify");
    // The merchant behind a wallet id is resolvable for
    // fee-deduction records (merchant + invoice).
    assert_eq!(reg.merchant_of("m-a-upi"), Some("merchant-a"));
    assert_eq!(reg.merchant_of("missing"), None);
}

#[test]
fn merchant_main_wallet_and_operator_main_wallet_coexist() {
    let mut reg = WalletRegistry::new();
    // A merchant may register its OWN main stablecoin wallet at
    // merchant scope (same model as the operator's).
    let mut merchant_main = main_wallet_entry();
    merchant_main.id = "m-a-main".into();
    merchant_main.scope = WalletScope::Merchant {
        merchant_id: "merchant-a".into(),
        tenant_id: None,
    };
    reg.register("merchant-a", merchant_main, 1)
        .expect("merchant main wallet");
    reg.register("operator-1", main_wallet_entry(), 1)
        .expect("operator main wallet");
    assert_eq!(reg.merchant_of("main-base"), None);
    assert_eq!(reg.merchant_of("m-a-main"), Some("merchant-a"));
    let view: &dyn WalletRegistryView = &reg;
    assert_eq!(
        view.main_wallet(None, ChainKind::Base).expect("op").id,
        "main-base"
    );
    assert_eq!(
        view.main_wallet(Some("merchant-a"), ChainKind::Base)
            .expect("merchant")
            .id,
        "m-a-main"
    );
}

#[test]
fn signed_policy_binds_only_at_matching_scope() {
    let mut reg = WalletRegistry::new();
    reg.register("merchant-a", merchant_upi("m-a-upi", "merchant-a"), 1)
        .expect("register");
    activate(&mut reg, "m-a-upi");
    // An operator-scope policy cannot bind a merchant wallet.
    assert_eq!(
        reg.apply_signed_policy(
            &SignedWalletPolicy {
                wallet_id: "m-a-upi".into(),
                merchant_id: None,
                limit_minor: Some(10),
                paused: true,
                epoch: 1,
                fee_sweep_threshold_minor: None,
                fee_sweep_hard_cap_minor: None,
            },
            20,
        ),
        Err(RegistryError::ScopeDenied("m-a-upi".into()))
    );
    // A policy naming a different merchant cannot bind either.
    assert!(reg
        .apply_signed_policy(
            &SignedWalletPolicy {
                wallet_id: "m-a-upi".into(),
                merchant_id: Some("merchant-b".into()),
                limit_minor: Some(10),
                paused: true,
                epoch: 1,
                fee_sweep_threshold_minor: None,
                fee_sweep_hard_cap_minor: None,
            },
            20,
        )
        .is_err());
    // The matching merchant scope binds: paused and limited.
    reg.apply_signed_policy(
        &SignedWalletPolicy {
            wallet_id: "m-a-upi".into(),
            merchant_id: Some("merchant-a".into()),
            limit_minor: Some(10),
            paused: true,
            epoch: 1,
            fee_sweep_threshold_minor: None,
            fee_sweep_hard_cap_minor: None,
        },
        20,
    )
    .expect("matching scope policy");
    assert_eq!(
        reg.wallet("m-a-upi").expect("present").status,
        WalletStatus::Paused
    );
    // Merchant policy wire shape carries merchantId.
    let json = serde_json::to_string(&SignedWalletPolicy {
        wallet_id: "m-a-upi".into(),
        merchant_id: Some("merchant-a".into()),
        limit_minor: Some(10),
        paused: true,
        epoch: 1,
        fee_sweep_threshold_minor: None,
        fee_sweep_hard_cap_minor: None,
    })
    .expect("serialize");
    assert_eq!(
        json,
        "{\"walletId\":\"m-a-upi\",\"merchantId\":\"merchant-a\",\"limitMinor\":10,\"paused\":true,\"epoch\":1}"
    );
}

#[test]
fn operator_cannot_directly_mutate_a_merchant_wallet_status() {
    // Item K operator bound: direct status writes by the
    // operator scope reach only operator-scope entries. A
    // merchant wallet's status moves through the merchant
    // himself or the signed-policy limit/pause channel.
    let mut reg = WalletRegistry::new();
    reg.register("merchant-a", merchant_upi("m-a-upi", "merchant-a"), 1)
        .expect("register merchant wallet");
    reg.register("operator-1", upi_entry(), 1)
        .expect("register operator wallet");
    assert_eq!(
        reg.set_status_scoped(
            "operator-1",
            &WalletScope::node_operator(),
            "m-a-upi",
            WalletStatus::Verified,
            2,
        ),
        Err(RegistryError::ScopeDenied("m-a-upi".into()))
    );
    // The operator's own entry still moves through the scoped
    // path (verification first, as the transition rules demand).
    reg.set_verification(
        "operator-1",
        "upi-main",
        Verification::Attestation {
            by: "operator-1".into(),
            at: 2,
        },
        2,
    )
    .expect("attest own");
    reg.set_status_scoped(
        "operator-1",
        &WalletScope::node_operator(),
        "upi-main",
        WalletStatus::Verified,
        3,
    )
    .expect("operator verifies own wallet");
    // Read-only oversight is unchanged: the operator scope
    // still sees the merchant entry.
    assert!(reg
        .wallet_scoped(&WalletScope::node_operator(), "m-a-upi")
        .is_some());
    // And the signed-policy channel still pauses the merchant
    // wallet — that is the operator/platform path that remains.
    activate(&mut reg, "m-a-upi");
    reg.apply_signed_policy(
        &SignedWalletPolicy {
            wallet_id: "m-a-upi".into(),
            merchant_id: Some("merchant-a".into()),
            limit_minor: Some(500),
            paused: true,
            epoch: 1,
            fee_sweep_threshold_minor: None,
            fee_sweep_hard_cap_minor: None,
        },
        20,
    )
    .expect("signed policy pauses merchant wallet");
    assert_eq!(
        reg.wallet_scoped(&WalletScope::node_operator(), "m-a-upi")
            .expect("entry")
            .status,
        WalletStatus::Paused
    );
}
