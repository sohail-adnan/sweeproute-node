//! Merchant off-ramp scope proofs (feature `offramp`).
//!
//! Scratch Postgres + a real HTTP server, same harness as
//! the fiat rail tests. The assertions pin the design's
//! scope rules:
//! - the operator cannot click for a merchant (every
//!   merchant route refuses him, including job creation);
//! - a merchant cannot use the operator's oversight route;
//! - the operator CAN read oversight (read-only);
//! - one merchant can never read another merchant's job —
//!   403 through the other project path (no membership),
//!   404 through his own (the job is indistinguishable from
//!   missing);
//! - a bank or key change needs a SECOND project member:
//!   the proposer cannot approve his own change, a second
//!   member can, and approval starts the cooling period
//!   instead of applying the change.

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use reqwest::StatusCode;
use uuid::Uuid;

use crate::api::tests::{start_test_server, test_state};
use crate::api::{RateLimiter, SENSITIVE_AUTH_MAX_ATTEMPTS, SENSITIVE_AUTH_WINDOW_SECS};
use crate::auth::{issue_session_token, SessionClaims};
use crate::db::{NodeDb, OfframpConnectionRecord};
use crate::exchange_conversion::SellRule;
use crate::offramp::{JobStage, OfframpJob, OfframpStore};
use crate::wallet_registry::{
    Rail, Verification, WalletEntry, WalletKind, WalletScope, WalletStatus,
};

fn test_db_url() -> String {
    std::env::var("SWEEPROUTE_TEST_DATABASE_URL").expect(
        "SWEEPROUTE_TEST_DATABASE_URL must point at a scratch Postgres (CI service); \
         off-ramp handler tests must not silently skip",
    )
}

struct Fixture {
    base: String,
    server: tokio::task::JoinHandle<()>,
    secrets_dir: std::path::PathBuf,
    db: NodeDb,
    tenant_id: Uuid,
    project_a: Uuid,
    project_b: Uuid,
    operator_token: String,
    merchant_token: String,
    second_member_token: String,
    other_merchant_token: String,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.server.abort();
        let _ = std::fs::remove_dir_all(&self.secrets_dir);
    }
}

async fn token_for(
    db: &NodeDb,
    tenant_id: Uuid,
    user_id: Uuid,
    email: &str,
    role: &str,
    secret: &[u8],
) -> String {
    let family_id = db
        .create_refresh_family(
            tenant_id,
            user_id,
            &crate::auth::sha256_hex(&format!("refresh-{email}")),
            1,
        )
        .await
        .expect("create session family");
    issue_session_token(
        secret,
        &SessionClaims {
            user_id,
            tenant_id,
            email: email.to_string(),
            role: role.to_string(),
            family_id: Some(family_id),
            exp: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("system time")
                .as_secs()
                + 600,
        },
    )
    .expect("session token")
}

async fn fixture() -> Fixture {
    let url = test_db_url();
    let suffix = format!("offramp_scope_{}", Uuid::new_v4().simple());
    let db = NodeDb::connect_isolated_test_db(&url, &suffix).await;
    db.migrate().await.expect("migrate isolated test db");
    let (tenant, root_row) = db
        .create_initial_setup(
            "tenant-offramp-scope",
            "hybrid",
            "0x0000000000000000000000000000000000000000",
            "root-offramp@test.local",
            "test-password-hash",
        )
        .await
        .expect("create test tenant");
    let session_secret: &[u8] = b"offramp-test-session-secret-material";
    let operator_token = token_for(
        &db,
        tenant.id,
        root_row.id,
        "root-offramp@test.local",
        "root",
        session_secret,
    )
    .await;
    let project_a = make_project(&db, tenant.id, "Offramp A").await;
    let project_b = make_project(&db, tenant.id, "Offramp B").await;
    let merchant_token = make_member(
        &db,
        tenant.id,
        "merchant-a@test.local",
        project_a,
        session_secret,
    )
    .await;
    let second_member_token = make_member(
        &db,
        tenant.id,
        "merchant-a2@test.local",
        project_a,
        session_secret,
    )
    .await;
    let other_merchant_token = make_member(
        &db,
        tenant.id,
        "merchant-b@test.local",
        project_b,
        session_secret,
    )
    .await;
    let (mut state, secrets_dir) = test_state(
        RateLimiter::new(1000, 60),
        RateLimiter::new(SENSITIVE_AUTH_MAX_ATTEMPTS, SENSITIVE_AUTH_WINDOW_SECS),
        session_secret.to_vec(),
    );
    let state_mut = Arc::get_mut(&mut state).expect("unique test state");
    state_mut.db = db.clone();
    // Merchant A's registered bank account entry, the only
    // bank identity his connection may name.
    state_mut
        .wallet_registry
        .lock()
        .expect("registry")
        .register(
            "merchant-a@test.local",
            WalletEntry {
                id: "bank-a".to_string(),
                scope: WalletScope::Merchant {
                    merchant_id: project_a.to_string(),
                    tenant_id: None,
                },
                kind: WalletKind::Fiat { rail: Rail::Iban },
                identifier: "AE000000000000000000001".to_string(),
                currency: "AED".to_string(),
                status: WalletStatus::Active,
                verification: Verification::None,
                limit_minor: None,
                allowance_cap_minor: None,
                allowance_remaining_minor: None,
                allowance_reporting_enabled: false,
                fee_sweep_threshold_minor: None,
                fee_sweep_hard_cap_minor: None,
                policy_epoch: 0,
            },
            1,
        )
        .expect("register bank entry");
    state_mut.factories.insert(
        84532,
        sweeproute_core::evm::parse_address("0x1000000000000000000000000000000000000001")
            .expect("factory address"),
    );
    state_mut.chain_rpcs.insert(
        84532,
        crate::rpc::ChainRpcConfig {
            chain_id: 84532,
            rpc_urls: vec!["http://127.0.0.1:9".to_string()],
            confirmations: 1,
            max_block_span: 100,
        },
    );
    {
        let mut reg = state_mut.wallet_registry.lock().expect("registry");
        reg.register(
            "root",
            WalletEntry {
                id: "wallet-usdc-base".to_string(),
                scope: WalletScope::Merchant {
                    merchant_id: project_a.to_string(),
                    tenant_id: Some(tenant.id),
                },
                kind: WalletKind::Stablecoin {
                    chain: crate::wallet_registry::ChainKind::Base,
                },
                identifier: "0x1000000000000000000000000000000000000099".to_string(),
                currency: "USDC".to_string(),
                status: WalletStatus::Active,
                verification: Verification::None,
                limit_minor: None,
                allowance_cap_minor: None,
                allowance_remaining_minor: None,
                allowance_reporting_enabled: false,
                fee_sweep_threshold_minor: None,
                fee_sweep_hard_cap_minor: None,
                policy_epoch: 0,
            },
            1,
        )
        .expect("register stablecoin entry");
        reg.set_verification(
            "root",
            "wallet-usdc-base",
            Verification::Attestation {
                by: "root".to_string(),
                at: 2,
            },
            2,
        )
        .expect("verify stablecoin entry");
        reg.set_status("root", "wallet-usdc-base", WalletStatus::Verified, 3)
            .expect("verify status");
        reg.set_status("root", "wallet-usdc-base", WalletStatus::Active, 4)
            .expect("activate stablecoin entry");
    }
    let (base, server) = start_test_server(Arc::clone(&state)).await;
    Fixture {
        base,
        server,
        secrets_dir,
        db,
        tenant_id: tenant.id,
        project_a,
        project_b,
        operator_token,
        merchant_token,
        second_member_token,
        other_merchant_token,
    }
}

async fn make_project(db: &NodeDb, tenant_id: Uuid, name: &str) -> Uuid {
    db.create_project(
        tenant_id,
        name,
        "0x1000000000000000000000000000000000000003",
        "merchant_absorbs",
        None,
        "secret://file/test-webhook-ref",
        "test-webhook-fingerprint",
        &crate::auth::sha256_hex(&format!("test-api-key-{name}-{tenant_id}")),
        0,
    )
    .await
    .expect("create test project")
    .id
}

async fn make_member(
    db: &NodeDb,
    tenant_id: Uuid,
    email: &str,
    project: Uuid,
    secret: &[u8],
) -> String {
    let user_id = db
        .create_user(tenant_id, email, "test-password-hash", "merchant_admin")
        .await
        .expect("create merchant user");
    db.upsert_membership(tenant_id, user_id, project, "merchant_admin")
        .await
        .expect("grant membership");
    token_for(db, tenant_id, user_id, email, "merchant_admin", secret).await
}

fn client() -> reqwest::Client {
    reqwest::Client::new()
}

/// Insert one connection + one job for project A directly
/// in the store (no venue involved): the read-scope proofs
/// exercise stored money state, not the conversion flow.
async fn seed_job(fx: &Fixture) -> Uuid {
    let now = time::OffsetDateTime::UNIX_EPOCH;
    let connection_id = Uuid::new_v4();
    fx.db
        .upsert_offramp_connection(&OfframpConnectionRecord {
            id: connection_id,
            tenant_id: fx.tenant_id,
            project_id: fx.project_a,
            exchange_profile: "fixture".to_string(),
            base_url: "http://127.0.0.1:9".to_string(),
            api_key_ref: "secret://file/test-key".to_string(),
            bank_wallet_entry_id: "bank-a".to_string(),
            exchange_bank_id: "bank-1".to_string(),
            fiat_currency: "AED".to_string(),
            sell_rule: "market".to_string(),
            limit_floor_rate: None,
            daily_cap_minor: None,
            status: "active".to_string(),
            pending_bank_wallet_entry_id: None,
            pending_exchange_bank_id: None,
            pending_api_key_ref: None,
            pending_proposed_by: None,
            pending_proposed_at: None,
            pending_effective_at: None,
            created_at: now,
            updated_at: now,
        })
        .await
        .expect("seed connection");
    let job_id = Uuid::new_v4();
    fx.db
        .offramp_store()
        .create_job(&OfframpJob {
            id: job_id,
            tenant_id: fx.tenant_id,
            project_id: fx.project_a,
            connection_id,
            wallet_entry_id: "wallet-a".to_string(),
            wallet_address: "0x1111111111111111111111111111111111111111".to_string(),
            chain_id: 84532,
            asset: "USDC".to_string(),
            network: "base".to_string(),
            decimals: 6,
            amount_minor: 100_000_000,
            fiat_currency: "AED".to_string(),
            sell_rule: SellRule::Market,
            exchange_bank_id: "bank-1".to_string(),
            deposit_address: "0x2222222222222222222222222222222222222222".to_string(),
            deposit_memo: None,
            estimate_rate: None,
            estimate_fiat_minor: None,
            estimate_fee_minor: None,
            transfer_tx_hash: None,
            exchange_deposit_id: None,
            credited_amount_minor: None,
            sell_order_id: None,
            gross_fiat_minor: None,
            trading_fee_fiat_minor: None,
            net_fiat_minor: None,
            withdrawal_id: None,
            withdrawal_fee_fiat_minor: None,
            final_fiat_minor: None,
            stage: JobStage::AwaitingTransfer,
            failed_stage: None,
            failure_reason: None,
            created_at: 1,
            updated_at: 1,
        })
        .await
        .expect("seed job");
    job_id
}

#[tokio::test]
async fn operator_cannot_click_for_a_merchant() {
    let fx = fixture().await;
    let http = client();
    let jobs_url = format!("{}/api/projects/{}/offramp/jobs", fx.base, fx.project_a);
    let created = http
        .post(&jobs_url)
        .bearer_auth(&fx.operator_token)
        .json(&serde_json::json!({ "walletEntryId": "wallet-a", "amountMinor": 100 }))
        .send()
        .await
        .expect("operator create job");
    assert_eq!(created.status(), StatusCode::FORBIDDEN);
    let balances = http
        .get(format!(
            "{}/api/projects/{}/offramp/balances",
            fx.base, fx.project_a
        ))
        .bearer_auth(&fx.operator_token)
        .send()
        .await
        .expect("operator balances");
    assert_eq!(balances.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn merchant_cannot_use_operator_oversight_but_operator_can_read_it() {
    let fx = fixture().await;
    let job_id = seed_job(&fx).await;
    let http = client();
    let oversight = format!("{}/api/offramp/jobs", fx.base);
    let merchant_view = http
        .get(&oversight)
        .bearer_auth(&fx.merchant_token)
        .send()
        .await
        .expect("merchant oversight");
    assert_eq!(merchant_view.status(), StatusCode::FORBIDDEN);
    let operator_view = http
        .get(&oversight)
        .bearer_auth(&fx.operator_token)
        .send()
        .await
        .expect("operator oversight");
    assert_eq!(operator_view.status(), StatusCode::OK);
    let body: serde_json::Value = operator_view.json().await.expect("oversight json");
    let jobs = body["jobs"].as_array().expect("jobs array");
    assert!(
        jobs.iter().any(|job| job["id"] == job_id.to_string()),
        "oversight must list the merchant's job"
    );
}

#[tokio::test]
async fn cross_merchant_job_reads_are_refused() {
    let fx = fixture().await;
    let job_id = seed_job(&fx).await;
    let http = client();
    // Merchant B through merchant A's path: no membership, 403.
    let via_a = http
        .get(format!(
            "{}/api/projects/{}/offramp/jobs/{}",
            fx.base, fx.project_a, job_id
        ))
        .bearer_auth(&fx.other_merchant_token)
        .send()
        .await
        .expect("B via A path");
    assert_eq!(via_a.status(), StatusCode::FORBIDDEN);
    // Merchant B through his own path with A's job id: the
    // job is indistinguishable from missing, 404.
    let via_b = http
        .get(format!(
            "{}/api/projects/{}/offramp/jobs/{}",
            fx.base, fx.project_b, job_id
        ))
        .bearer_auth(&fx.other_merchant_token)
        .send()
        .await
        .expect("B via B path");
    assert_eq!(via_b.status(), StatusCode::NOT_FOUND);
    // Merchant A reads his own job.
    let own = http
        .get(format!(
            "{}/api/projects/{}/offramp/jobs/{}",
            fx.base, fx.project_a, job_id
        ))
        .bearer_auth(&fx.merchant_token)
        .send()
        .await
        .expect("A own job");
    assert_eq!(own.status(), StatusCode::OK);
}

#[tokio::test]
async fn bank_change_needs_a_second_member_and_then_cools() {
    let fx = fixture().await;
    let http = client();
    let conn_url = format!(
        "{}/api/projects/{}/offramp/connection",
        fx.base, fx.project_a
    );
    let body = |bank_id: &str| {
        serde_json::json!({
            "exchangeProfile": "fixture",
            "baseUrl": "http://127.0.0.1:9",
            "apiKeyRef": "secret://file/test-key",
            "bankWalletEntryId": "bank-a",
            "exchangeBankId": bank_id,
            "fiatCurrency": "AED",
            "sellRule": "market",
            "limitFloorRate": null,
            "dailyCapMinor": null,
        })
    };
    let created = http
        .put(&conn_url)
        .bearer_auth(&fx.merchant_token)
        .json(&body("bank-1"))
        .send()
        .await
        .expect("create connection");
    assert_eq!(created.status(), StatusCode::OK);
    // Propose a bank change: stored as pending, current bank unchanged.
    let proposed = http
        .put(&conn_url)
        .bearer_auth(&fx.merchant_token)
        .json(&body("bank-2"))
        .send()
        .await
        .expect("propose change");
    assert_eq!(proposed.status(), StatusCode::OK);
    let proposed_body: serde_json::Value = proposed.json().await.expect("proposed json");
    assert_eq!(proposed_body["connection"]["exchangeBankId"], "bank-1");
    assert_eq!(
        proposed_body["connection"]["pendingChange"]["exchangeBankId"],
        "bank-2"
    );
    assert!(proposed_body["connection"]["pendingChange"]["effectiveAt"].is_null());
    // The proposer cannot approve his own change.
    let approve_url = format!("{conn_url}/approve-change");
    let self_approval = http
        .post(&approve_url)
        .bearer_auth(&fx.merchant_token)
        .send()
        .await
        .expect("self approval");
    assert_eq!(self_approval.status(), StatusCode::FORBIDDEN);
    // A second member of the same project can; approval
    // starts the cooling period, it does not apply.
    let approved = http
        .post(&approve_url)
        .bearer_auth(&fx.second_member_token)
        .send()
        .await
        .expect("second member approval");
    assert_eq!(approved.status(), StatusCode::OK);
    let approved_body: serde_json::Value = approved.json().await.expect("approved json");
    assert_eq!(approved_body["connection"]["exchangeBankId"], "bank-1");
    let effective_at = approved_body["connection"]["pendingChange"]["effectiveAt"]
        .as_i64()
        .expect("cooling effective time set by approval");
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system time")
        .as_secs() as i64;
    assert!(
        effective_at > now && effective_at <= now + 86_400,
        "cooling must end within the configured 24h default"
    );
    // Cancel clears the proposal; the operator fallback can
    // approve a fresh one for this (multi-member) project too.
    let cancelled = http
        .post(format!("{conn_url}/cancel-change"))
        .bearer_auth(&fx.merchant_token)
        .send()
        .await
        .expect("cancel change");
    assert_eq!(cancelled.status(), StatusCode::OK);
    let reproposed = http
        .put(&conn_url)
        .bearer_auth(&fx.merchant_token)
        .json(&body("bank-2"))
        .send()
        .await
        .expect("re-propose change");
    assert_eq!(reproposed.status(), StatusCode::OK);
    let reproposed_body: serde_json::Value = reproposed.json().await.expect("reproposed json");
    let connection_id = reproposed_body["connection"]["id"]
        .as_str()
        .expect("connection id")
        .to_string();
    let operator_approved = http
        .post(format!(
            "{}/api/offramp/connections/{}/approve-change",
            fx.base, connection_id
        ))
        .bearer_auth(&fx.operator_token)
        .send()
        .await
        .expect("operator fallback approval");
    assert_eq!(operator_approved.status(), StatusCode::OK);
}

#[tokio::test]
async fn offramp_create_job_nonpositive_amount_and_percent_rejected() {
    let fx = fixture().await;
    let _ = seed_job(&fx).await;
    let http = reqwest::Client::new();
    let wallet_id = "wallet-usdc-base";
    let jobs_url = format!("{}/api/projects/{}/offramp/jobs", fx.base, fx.project_a);

    for bad_amount in [0_i64, -5_i64] {
        let resp = http
            .post(&jobs_url)
            .bearer_auth(&fx.merchant_token)
            .json(&serde_json::json!({
                "walletEntryId": wallet_id,
                "amountMinor": bad_amount,
            }))
            .send()
            .await
            .expect("offramp bad amount");
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        assert_eq!(
            status,
            StatusCode::BAD_REQUEST,
            "expected 400 for offramp amountMinor={bad_amount}, got {status}: {body}"
        );
    }

    for bad_percent in [0_u32, 101_u32] {
        let resp = http
            .post(&jobs_url)
            .bearer_auth(&fx.merchant_token)
            .json(&serde_json::json!({
                "walletEntryId": wallet_id,
                "percent": bad_percent,
            }))
            .send()
            .await
            .expect("offramp bad percent");
        assert_eq!(
            resp.status(),
            StatusCode::BAD_REQUEST,
            "expected 400 for offramp percent={bad_percent}"
        );
    }
}
