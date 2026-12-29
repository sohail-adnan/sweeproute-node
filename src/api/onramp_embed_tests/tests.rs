//! Embedded on-ramp DB tests (feature `onramp-embed`): the
//! money path end to end at the persistence layer — session
//! create, provider claim, watcher arrival, reconcile, and the
//! exactly-once unified-checkout close via `card_onramp`.
//!
//! The rule under test, stated once: a provider webhook is a
//! claim and never closes anything; only a confirmed on-chain
//! arrival closes the checkout, and classification reuses the
//! existing partial-payment policy.
//!
//! Fixtures are shared with the fiat handler tests
//! (`super::fiat_tests`); the on-ramp rows are seeded and driven
//! through `NodeDb` directly.

use uuid::Uuid;

use super::fiat_tests::{merchant_fixture, MerchantFixture};
use crate::db::{NewOnrampSession, OnrampArrivalOutcome, OnrampWebhookOutcome};
use crate::onramp_embed::{ProviderOrder, ProviderOrderStatus, SessionStatus};

const USDC_BASE: &str = "0x833589fcd6edb6e08f4c7c32d4f71b54bda02913";
const WALLET: &str = "0x3000000000000000000000000000000000000003";
const EXPECTED_MINOR: u128 = 10_000_000;

struct Seeded {
    tenant_id: Uuid,
    project_id: Uuid,
    payment_id: Uuid,
    checkout_id: Uuid,
}

async fn seed(fx: &MerchantFixture) -> Seeded {
    let pool = fx.db.test_pool();
    let project_id = fx.project_a;
    let tenant_id: Uuid = sqlx::query_scalar("SELECT tenant_id FROM projects WHERE id = $1")
        .bind(project_id)
        .fetch_one(pool)
        .await
        .expect("project tenant");

    let deposit_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO deposit_addresses (id, project_id, chain_id, order_id, order_id_bytes32, salt, recipient_address, operator_collector, deposit_address)
         VALUES ($1, $2, 8453, 'onramp-order-1', '0x00', 'salt-1', $3, $3, $3)",
    )
    .bind(deposit_id)
    .bind(project_id)
    .bind(WALLET)
    .execute(pool)
    .await
    .expect("seed deposit address");

    let payment_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO payments (id, project_id, deposit_address_id, chain_id, token_address, token_symbol, token_decimals, base_amount, expected_amount, fee_payer_mode, expires_at)
         VALUES ($1, $2, $3, 8453, $4, 'USDC', 6, '10000000', '10000000', 'merchant_absorbs', now() + interval '1 hour')",
    )
    .bind(payment_id)
    .bind(project_id)
    .bind(deposit_id)
    .bind(USDC_BASE)
    .execute(pool)
    .await
    .expect("seed payment");

    let rail_account_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO fiat_rail_accounts (id, tenant_id, project_id, rail, vpa, payee_name, verification_status)
         VALUES ($1, $2, $3, 'upi', 'onramp-merchant@okaxis', 'Merchant A', 'verified')",
    )
    .bind(rail_account_id)
    .bind(tenant_id)
    .bind(project_id)
    .execute(pool)
    .await
    .expect("seed rail account");

    let invoice_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO fiat_invoices (id, tenant_id, project_id, rail_account_id, external_ref, amount_fiat_minor, currency, amount_usd_micros, txn_ref)
         VALUES ($1, $2, $3, $4, 'onramp-order-1', 10050, 'USD', 12000000, 'onramp-txn-1')",
    )
    .bind(invoice_id)
    .bind(tenant_id)
    .bind(project_id)
    .bind(rail_account_id)
    .execute(pool)
    .await
    .expect("seed fiat invoice");

    let checkout = fx
        .db
        .create_unified_checkout(tenant_id, payment_id, invoice_id)
        .await
        .expect("create unified checkout")
        .expect("checkout created");

    Seeded {
        tenant_id,
        project_id,
        payment_id,
        checkout_id: checkout.id,
    }
}

async fn create_session(fx: &MerchantFixture, seeded: &Seeded) -> Uuid {
    let payment = fx
        .db
        .get_public_checkout(seeded.payment_id)
        .await
        .expect("load payment")
        .expect("payment exists");
    let outcome = fx
        .db
        .create_onramp_session(&NewOnrampSession {
            unified_checkout_id: seeded.checkout_id,
            payment_id: seeded.payment_id,
            project_id: seeded.project_id,
            tenant_id: seeded.tenant_id,
            provider: "transak".to_string(),
            destination_address: WALLET.to_string(),
            chain_id: 8453,
            token_address: USDC_BASE.to_string(),
            asset: "USDC".to_string(),
            fiat_currency: "USD".to_string(),
            fiat_amount_minor: 10_050,
            expected_crypto_minor: EXPECTED_MINOR.to_string(),
            fee_bearer: "payer".to_string(),
            expires_at: payment.expires_at,
        })
        .await
        .expect("create session");
    assert!(outcome.created, "first create makes the row");
    outcome.record.id
}

fn settled_order(session_id: Uuid, claimed: &str) -> ProviderOrder {
    ProviderOrder {
        provider_order_id: "provider-order-1".to_string(),
        partner_order_id: session_id.to_string(),
        status: ProviderOrderStatus::Settled,
        delivered_amount: Some(claimed.parse().expect("decimal")),
        tx_hash: Some("0xabc".to_string()),
    }
}

#[tokio::test]
async fn full_cycle_closes_checkout_exactly_once() {
    let fx = merchant_fixture().await;
    let seeded = seed(&fx).await;
    let session_id = create_session(&fx, &seeded).await;

    // A second create returns the live session, not a new one.
    let payment = fx
        .db
        .get_public_checkout(seeded.payment_id)
        .await
        .unwrap()
        .unwrap();
    let again = fx
        .db
        .create_onramp_session(&NewOnrampSession {
            unified_checkout_id: seeded.checkout_id,
            payment_id: seeded.payment_id,
            project_id: seeded.project_id,
            tenant_id: seeded.tenant_id,
            provider: "transak".to_string(),
            destination_address: WALLET.to_string(),
            chain_id: 8453,
            token_address: USDC_BASE.to_string(),
            asset: "USDC".to_string(),
            fiat_currency: "USD".to_string(),
            fiat_amount_minor: 10_050,
            expected_crypto_minor: EXPECTED_MINOR.to_string(),
            fee_bearer: "payer".to_string(),
            expires_at: payment.expires_at,
        })
        .await
        .expect("second create");
    assert!(!again.created);
    assert_eq!(again.record.id, session_id);

    // The provider claim moves the session but closes NOTHING.
    let outcome = fx
        .db
        .apply_onramp_webhook(
            session_id,
            "transak",
            "hash-settled-1",
            &settled_order(session_id, "10"),
            Some(EXPECTED_MINOR),
        )
        .await
        .expect("apply webhook");
    assert_eq!(
        outcome,
        OnrampWebhookOutcome::Applied(SessionStatus::ProviderSettled)
    );
    let checkout = fx
        .db
        .get_unified_checkout(seeded.checkout_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(checkout.status, "open", "a provider claim never closes");

    // The same bytes again are a duplicate.
    let outcome = fx
        .db
        .apply_onramp_webhook(
            session_id,
            "transak",
            "hash-settled-1",
            &settled_order(session_id, "10"),
            Some(EXPECTED_MINOR),
        )
        .await
        .expect("replay webhook");
    assert_eq!(outcome, OnrampWebhookOutcome::Duplicate);

    // The watcher sees the delivery; before depth, no close.
    let arrival = fx
        .db
        .record_onramp_arrival(
            8453,
            WALLET,
            USDC_BASE,
            EXPECTED_MINOR,
            "0xabc",
            0,
            100,
            false,
        )
        .await
        .expect("record arrival");
    assert_eq!(arrival, OnrampArrivalOutcome::Recorded(session_id));
    let closed = fx
        .db
        .reconcile_onramp_arrivals(8453, 100, 12)
        .await
        .unwrap();
    assert!(closed.is_empty(), "unconfirmed arrival must not close");

    // At depth, the reconcile closes the checkout via card_onramp.
    let closed = fx
        .db
        .reconcile_onramp_arrivals(8453, 112, 12)
        .await
        .unwrap();
    assert_eq!(closed, vec![session_id]);
    let checkout = fx
        .db
        .get_unified_checkout(seeded.checkout_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(checkout.status, "closed");
    assert_eq!(checkout.closed_via.as_deref(), Some("card_onramp"));
    let session = fx.db.get_onramp_session(session_id).await.unwrap().unwrap();
    assert_eq!(session.status, "closed");
    assert!(session.arrival_confirmed);

    // Exactly once: a second reconcile closes nothing more.
    let closed = fx
        .db
        .reconcile_onramp_arrivals(8453, 200, 12)
        .await
        .unwrap();
    assert!(closed.is_empty());
    fx.cleanup();
}

#[tokio::test]
async fn underpaid_arrival_goes_to_review_and_checkout_stays_open() {
    let fx = merchant_fixture().await;
    let seeded = seed(&fx).await;
    let session_id = create_session(&fx, &seeded).await;

    let arrival = fx
        .db
        .record_onramp_arrival(8453, WALLET, USDC_BASE, 9_000_000, "0xdef", 1, 100, false)
        .await
        .expect("record arrival");
    assert_eq!(arrival, OnrampArrivalOutcome::Recorded(session_id));
    let closed = fx
        .db
        .reconcile_onramp_arrivals(8453, 112, 12)
        .await
        .unwrap();
    assert!(closed.is_empty());
    let session = fx.db.get_onramp_session(session_id).await.unwrap().unwrap();
    assert_eq!(session.status, "needs_review");
    assert_eq!(session.shortfall_minor.as_deref(), Some("1000000"));
    let checkout = fx
        .db
        .get_unified_checkout(seeded.checkout_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(checkout.status, "open");
    fx.cleanup();
}

#[tokio::test]
async fn webhook_for_unknown_session_is_recorded_not_found() {
    let fx = merchant_fixture().await;
    let unknown = Uuid::new_v4();
    let outcome = fx
        .db
        .apply_onramp_webhook(
            unknown,
            "transak",
            "hash-unknown-1",
            &settled_order(unknown, "10"),
            None,
        )
        .await
        .expect("apply webhook");
    assert_eq!(outcome, OnrampWebhookOutcome::NotFound);
    let outcome = fx
        .db
        .apply_onramp_webhook(
            unknown,
            "transak",
            "hash-unknown-1",
            &settled_order(unknown, "10"),
            None,
        )
        .await
        .expect("replay webhook");
    assert_eq!(outcome, OnrampWebhookOutcome::Duplicate);
    fx.cleanup();
}

#[tokio::test]
async fn settled_without_arrival_expires_with_the_flag_set() {
    let fx = merchant_fixture().await;
    let seeded = seed(&fx).await;
    // Create a session whose window has already lapsed.
    let past = time::OffsetDateTime::now_utc() - time::Duration::hours(2);
    let outcome = fx
        .db
        .create_onramp_session(&NewOnrampSession {
            unified_checkout_id: seeded.checkout_id,
            payment_id: seeded.payment_id,
            project_id: seeded.project_id,
            tenant_id: seeded.tenant_id,
            provider: "transak".to_string(),
            destination_address: WALLET.to_string(),
            chain_id: 8453,
            token_address: USDC_BASE.to_string(),
            asset: "USDC".to_string(),
            fiat_currency: "USD".to_string(),
            fiat_amount_minor: 10_050,
            expected_crypto_minor: EXPECTED_MINOR.to_string(),
            fee_bearer: "payer".to_string(),
            expires_at: past,
        })
        .await
        .expect("create session");
    let session_id = outcome.record.id;
    let applied = fx
        .db
        .apply_onramp_webhook(
            session_id,
            "transak",
            "hash-settled-late",
            &settled_order(session_id, "10"),
            Some(EXPECTED_MINOR),
        )
        .await
        .expect("apply webhook");
    assert_eq!(
        applied,
        OnrampWebhookOutcome::Applied(SessionStatus::ProviderSettled)
    );
    let expired = fx.db.expire_onramp_sessions().await.expect("expire");
    assert_eq!(expired, 1);
    let session = fx.db.get_onramp_session(session_id).await.unwrap().unwrap();
    assert_eq!(session.status, "expired");
    assert!(
        session.settled_unarrived,
        "the claim/delivery gap is flagged"
    );
    fx.cleanup();
}
