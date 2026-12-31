use super::*;

/// G-4: the fee-sweep hard cap pauses NEW crypto invoices
/// exactly like fiat ones. This mirrors the registry test
/// `hard_cap_pauses_new_invoices_until_sweep_lands` at HTTP
/// level for the crypto creation path (POST /api/payments):
/// below the cap creation succeeds, at the cap it is refused
/// with the paused shape and persists nothing, and once a
/// sweep lands and resets the accrual, creation succeeds
/// again. The registry is seeded directly (registration,
/// signed caps, accrual) because no HTTP route applies a
/// signed wallet policy; the creation attempts themselves
/// are real HTTP, and the gate they hit is the production
/// wiring.
#[tokio::test]
async fn g4_crypto_creation_pauses_at_hard_cap_until_sweep_lands() {
    let url = test_db_url();
    let suffix = format!("g4crypto_{}", Uuid::new_v4().simple());
    let db = NodeDb::connect_isolated_test_db(&url, &suffix).await;
    db.migrate().await.expect("migrate isolated test db");
    let (tenant, root) = db
        .create_initial_setup(
            "tenant-g4",
            "hybrid",
            "0x0000000000000000000000000000000000000000",
            "root-g4@test.local",
            "test-password-hash",
        )
        .await
        .expect("create test tenant");
    let project_id = db
        .create_project(
            tenant.id,
            "G4 Merchant",
            "0x1000000000000000000000000000000000000003",
            "merchant_absorbs",
            None,
            "secret://file/test-webhook-ref",
            "test-webhook-fingerprint",
            &crate::auth::sha256_hex(&format!("test-api-key-g4-{}", tenant.id)),
            0,
        )
        .await
        .expect("create test project")
        .id;
    let family_id = db
        .create_refresh_family(
            tenant.id,
            root.id,
            &crate::auth::sha256_hex(&format!("refresh-g4-{}", root.id)),
            1,
        )
        .await
        .expect("create session family");
    let signing_bytes: Vec<u8> = std::iter::repeat_n(9_u8, 32).collect();
    let token = issue_session_token(
        &signing_bytes,
        &SessionClaims {
            user_id: root.id,
            tenant_id: tenant.id,
            email: "root-g4@test.local".to_string(),
            role: "root".to_string(),
            family_id: Some(family_id),
            exp: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("system time")
                .as_secs()
                + 600,
        },
    )
    .expect("session token");
    let (mut state, secrets_dir) = test_state(
        RateLimiter::new(1000, 60),
        RateLimiter::new(SENSITIVE_AUTH_MAX_ATTEMPTS, SENSITIVE_AUTH_WINDOW_SECS),
        signing_bytes,
    );
    {
        let state_mut = Arc::get_mut(&mut state).expect("unique test state");
        state_mut.db = db.clone();
        state_mut.factories.insert(
            84532,
            sweeproute_core::evm::parse_address("0x1000000000000000000000000000000000000001")
                .expect("factory address"),
        );
    }
    // Seed the operator main wallet with signed fee-sweep
    // caps (threshold 1_000, hard cap 5_000), active.
    {
        let mut guard = state.wallet_registry.lock().expect("registry lock");
        guard
            .register(
                "operator",
                WalletEntry {
                    id: MAIN_WALLET.to_string(),
                    scope: WalletScope::node_operator(),
                    kind: WalletKind::Stablecoin {
                        chain: ChainKind::Base,
                    },
                    identifier: "0x1000000000000000000000000000000000000001".to_string(),
                    currency: "USDC".to_string(),
                    status: WalletStatus::Unverified,
                    verification: Verification::None,
                    limit_minor: None,
                    allowance_cap_minor: None,
                    allowance_remaining_minor: None,
                    allowance_reporting_enabled: false,
                    fee_sweep_threshold_minor: None,
                    fee_sweep_hard_cap_minor: None,
                    policy_epoch: 0,
                },
                1_700_000_000,
            )
            .expect("register main wallet");
        guard
            .set_verification(
                "operator",
                MAIN_WALLET,
                Verification::Attestation {
                    by: "operator".to_string(),
                    at: 1_700_000_001,
                },
                1_700_000_001,
            )
            .expect("verify main wallet");
        guard
            .set_status(
                "operator",
                MAIN_WALLET,
                WalletStatus::Verified,
                1_700_000_002,
            )
            .expect("verified status");
        guard
            .set_status("operator", MAIN_WALLET, WalletStatus::Active, 1_700_000_003)
            .expect("active status");
        guard
            .apply_signed_policy(
                &SignedWalletPolicy {
                    wallet_id: MAIN_WALLET.to_string(),
                    merchant_id: None,
                    limit_minor: None,
                    paused: false,
                    epoch: 1,
                    fee_sweep_threshold_minor: Some(1_000),
                    fee_sweep_hard_cap_minor: Some(5_000),
                },
                1_700_000_004,
            )
            .expect("signed caps policy");
    }
    let (base, server) = start_test_server(Arc::clone(&state)).await;
    let http = client();
    let create = |order_id: &str| {
        post_json(
            &http,
            format!("{base}/api/payments"),
            &token,
            json!({
                "projectId": project_id,
                "chainId": 84532,
                "orderId": order_id,
                "baseAmount": "100000000",
                "expiresMinutes": 30
            }),
        )
    };
    let payment_count = |db: NodeDb| async move {
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM payments WHERE project_id = $1")
            .bind(project_id)
            .fetch_one(db.test_pool())
            .await
            .expect("count payments")
    };

    // Below the hard cap (a sweep is due, but only the cap
    // pauses): creation succeeds.
    state
        .wallet_registry
        .lock()
        .expect("registry lock")
        .accrue_crypto_fee("system", MAIN_WALLET, 4_999, None, None, 1_700_000_005)
        .expect("accrue below cap");
    let (status, created) = create("g4-below-cap").await;
    assert_eq!(status, StatusCode::CREATED, "below cap: {created}");
    assert_eq!(payment_count(db.clone()).await, 1);

    // At the hard cap exactly: creation is refused with the
    // paused shape and nothing is persisted.
    state
        .wallet_registry
        .lock()
        .expect("registry lock")
        .accrue_crypto_fee("system", MAIN_WALLET, 1, None, None, 1_700_000_006)
        .expect("accrue to cap");
    let (status, refused) = create("g4-at-cap").await;
    assert_eq!(status, StatusCode::CONFLICT, "at cap: {refused}");
    assert!(
        refused["error"]
            .as_str()
            .is_some_and(|error| error.contains("fee-sweep hard cap")),
        "the refusal names the hard cap: {refused}"
    );
    assert_eq!(
        payment_count(db.clone()).await,
        1,
        "a refused creation persists no payment"
    );

    // The sweep lands and resets the accrual: the gate
    // reopens and creation succeeds again.
    state
        .wallet_registry
        .lock()
        .expect("registry lock")
        .run_fee_sweep_tick(
            MAIN_WALLET,
            "0x1000000000000000000000000000000000000001",
            &SweepOk,
            1_700_000_007,
        )
        .expect("sweep tick");
    let (status, created) = create("g4-after-sweep").await;
    assert_eq!(status, StatusCode::CREATED, "after sweep: {created}");
    assert_eq!(payment_count(db.clone()).await, 2);

    server.abort();
    let _ = std::fs::remove_dir_all(secrets_dir);
}
