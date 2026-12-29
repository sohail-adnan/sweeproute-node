use super::*;
use time::Duration;

fn now() -> OffsetDateTime {
    OffsetDateTime::from_unix_timestamp(1_700_000_000).expect("fixed test time")
}

fn maker() -> PayoutActor {
    PayoutActor {
        user: Uuid::from_u128(1),
        tenant: Uuid::from_u128(10),
        project: Uuid::from_u128(100),
    }
}

fn checker() -> PayoutActor {
    PayoutActor {
        user: Uuid::from_u128(2),
        ..maker()
    }
}

fn other_tenant() -> PayoutActor {
    PayoutActor {
        user: Uuid::from_u128(3),
        tenant: Uuid::from_u128(99),
        project: Uuid::from_u128(100),
    }
}

fn valid_input() -> CreatePayoutInput {
    CreatePayoutInput {
        chain_id: 84532,
        token_address: "0x1000000000000000000000000000000000000001".to_string(),
        token_symbol: "USDT".to_string(),
        token_decimals: 6,
        amount: "1000000".to_string(),
        recipient_address: "0x2000000000000000000000000000000000000002".to_string(),
        idempotency_key: "payout-1".to_string(),
    }
}

fn draft() -> Payout {
    Payout::new_draft(&maker(), &valid_input(), Uuid::from_u128(7), now()).expect("valid draft")
}

fn wrong_code_for(code: &str) -> String {
    if code == "000000" {
        "000001".to_string()
    } else {
        "000000".to_string()
    }
}

#[test]
fn mainnet_chain_ids_are_refused_and_nothing_is_created() {
    for chain_id in [1_i64, 56, 8453, 137, 42161] {
        let input = CreatePayoutInput {
            chain_id,
            ..valid_input()
        };
        let result = Payout::new_draft(&maker(), &input, Uuid::from_u128(7), now());
        assert_eq!(
            result,
            Err(PayoutError::ChainNotTestnet { chain_id }),
            "chain {chain_id} must be refused"
        );
    }
    for chain_id in [84532_i64, 97] {
        let input = CreatePayoutInput {
            chain_id,
            ..valid_input()
        };
        assert!(
            Payout::new_draft(&maker(), &input, Uuid::from_u128(7), now()).is_ok(),
            "testnet {chain_id} must be accepted"
        );
    }
}

#[test]
fn invalid_amounts_and_addresses_are_refused() {
    for amount in ["0", "-5", "1.5", "", "abc"] {
        let input = CreatePayoutInput {
            amount: amount.to_string(),
            ..valid_input()
        };
        assert!(
            matches!(
                Payout::new_draft(&maker(), &input, Uuid::from_u128(7), now()),
                Err(PayoutError::Validation(_))
            ),
            "amount {amount:?} must be refused"
        );
    }
    for address in [
        "not-an-address",
        "0x1234",
        "2000000000000000000000000000000000000002",
    ] {
        let input = CreatePayoutInput {
            recipient_address: address.to_string(),
            ..valid_input()
        };
        assert!(
            matches!(
                Payout::new_draft(&maker(), &input, Uuid::from_u128(7), now()),
                Err(PayoutError::Validation(_))
            ),
            "address {address:?} must be refused"
        );
    }
}

#[test]
fn recipient_checksum_is_the_eip55_checksum_of_the_recipient() {
    // The EIP-55 specification's own test vector: the all-lowercase
    // address checksums to this exact mixed-case string. The schema
    // column `recipient_checksum` must hold this value, not the raw
    // input and not an invented digest.
    let input = CreatePayoutInput {
        recipient_address: "0xde0b295669a9fd93d5f28d9ec85e40f4cb697bae".to_string(),
        ..valid_input()
    };
    let payout =
        Payout::new_draft(&maker(), &input, Uuid::from_u128(7), now()).expect("valid draft");
    assert_eq!(
        payout.recipient_checksum(),
        "0xde0B295669a9FD93d5F28D9Ec85E40f4cb697BAe"
    );
    assert_eq!(
        recipient_checksum("0xde0b295669a9fd93d5f28d9ec85e40f4cb697bae")
            .expect("checksum of a valid address"),
        payout.recipient_checksum()
    );
    assert!(matches!(
        recipient_checksum("not-an-address"),
        Err(PayoutError::Validation(_))
    ));
}

#[test]
fn payout_times_are_timestamps_not_integer_seconds() {
    let mut payout = draft();
    assert_eq!(payout.created_at(), now());
    assert_eq!(payout.updated_at(), now());
    assert_eq!(payout.approved_at(), None);
    let issued = payout
        .issue_otp(&maker(), b"entropy-a", now())
        .expect("issue");
    assert_eq!(issued.expires_at, now() + Duration::seconds(OTP_TTL_SECS));
    payout
        .approve(&checker(), &issued.code, now())
        .expect("approve");
    assert_eq!(payout.approved_at(), Some(now()));
    let challenge = payout.otp().expect("challenge stored");
    assert_eq!(challenge.used_at(), Some(now()));
    assert_eq!(challenge.expires_at(), issued.expires_at);
}

#[test]
fn maker_cannot_approve_own_payout() {
    let mut payout = draft();
    let issued = payout
        .issue_otp(&maker(), b"entropy-a", now())
        .expect("issue");
    let result = payout.approve(&maker(), &issued.code, now());
    assert_eq!(result, Err(PayoutError::SelfApproval));
    assert_eq!(payout.status(), PayoutStatus::Draft);
    assert_eq!(payout.approver_user_id(), None);
}

#[test]
fn wrong_otp_is_refused_and_right_otp_approves_exactly_once() {
    let mut payout = draft();
    let issued = payout
        .issue_otp(&maker(), b"entropy-b", now())
        .expect("issue");
    assert_eq!(issued.code.len(), 6);
    assert!(issued.code.bytes().all(|byte| byte.is_ascii_digit()));

    let wrong = wrong_code_for(&issued.code);
    assert_eq!(
        payout.approve(&checker(), &wrong, now()),
        Err(PayoutError::InvalidOtp),
        "a wrong code must never be accepted"
    );
    assert_eq!(payout.status(), PayoutStatus::Draft);
    assert_eq!(payout.approver_user_id(), None);

    payout
        .approve(&checker(), &issued.code, now())
        .expect("right code approves");
    assert_eq!(payout.status(), PayoutStatus::Approved);
    assert_eq!(payout.approver_user_id(), Some(checker().user));

    // Single use + state: the same code cannot approve again.
    assert_eq!(
        payout.approve(&checker(), &issued.code, now()),
        Err(PayoutError::InvalidTransition)
    );
}

#[test]
fn otp_is_single_use_at_challenge_level_and_expires() {
    let (mut challenge, issued) = OtpChallenge::issue(Uuid::from_u128(7), b"entropy-c", now());
    assert_eq!(
        challenge.verify(&wrong_code_for(&issued.code), now()),
        Err(PayoutError::InvalidOtp)
    );
    assert!(
        !challenge.is_used(),
        "wrong code must not burn the challenge"
    );
    assert_eq!(challenge.verify(&issued.code, now()), Ok(()));
    assert!(challenge.is_used());
    assert_eq!(challenge.used_at(), Some(now()));
    assert_eq!(
        challenge.verify(&issued.code, now()),
        Err(PayoutError::OtpAlreadyUsed),
        "replay must be refused"
    );

    let (mut expired, issued) = OtpChallenge::issue(Uuid::from_u128(8), b"entropy-d", now());
    assert_eq!(
        expired.verify(&issued.code, now() + Duration::seconds(OTP_TTL_SECS + 1)),
        Err(PayoutError::OtpExpired)
    );
}

#[test]
fn cross_tenant_calls_are_refused_before_any_mutation() {
    let mut payout = draft();
    let issued = payout
        .issue_otp(&maker(), b"entropy-e", now())
        .expect("issue");
    let before = payout.clone();

    assert_eq!(
        payout.approve(&other_tenant(), &issued.code, now()),
        Err(PayoutError::CrossTenant)
    );
    assert_eq!(
        payout.issue_otp(&other_tenant(), b"entropy-x", now()),
        Err(PayoutError::CrossTenant)
    );
    assert_eq!(
        payout.submit(&other_tenant()),
        Err(PayoutError::CrossTenant)
    );
    assert_eq!(
        payout.check_scope(&other_tenant()),
        Err(PayoutError::CrossTenant)
    );

    assert_eq!(before, payout, "cross-tenant calls must mutate nothing");
    assert_eq!(payout.status(), PayoutStatus::Draft);
    // The real approver can still use the original code: the
    // cross-tenant attempt did not burn it.
    assert!(payout.approve(&checker(), &issued.code, now()).is_ok());
}

#[test]
fn submit_never_invents_a_transaction_hash() {
    let mut payout = draft();
    // Draft cannot be submitted at all.
    assert_eq!(payout.submit(&maker()), Err(PayoutError::InvalidTransition));
    let issued = payout
        .issue_otp(&maker(), b"entropy-f", now())
        .expect("issue");
    payout
        .approve(&checker(), &issued.code, now())
        .expect("approve");

    assert_eq!(
        payout.submit(&checker()),
        Err(PayoutError::NotSubmitted),
        "with no chain submitter wired, submit must refuse honestly"
    );
    assert_eq!(payout.status(), PayoutStatus::Approved);
    assert_eq!(payout.tx_hash(), None, "no hash may be invented");
}

/// Full store proof against a real PostgreSQL database: the
/// records live in the `foundation_payouts` table (migration
/// 0016), with the EIP-55 `recipient_checksum` and
/// `TIMESTAMPTZ` times the schema requires. Fails closed
/// without `SWEEPROUTE_TEST_DATABASE_URL`, like the other
/// DB-backed clause tests in this repository.
#[tokio::test]
async fn db_store_round_trips_payouts_with_checksum_and_timestamps() {
    use crate::db::NodeDb;
    use sqlx::Row as _;

    let url = std::env::var("SWEEPROUTE_TEST_DATABASE_URL").expect(
        "SWEEPROUTE_TEST_DATABASE_URL must point at a scratch Postgres (CI service); \
         the payout DB-store proof must not silently skip",
    );
    let db_name = url
        .split('?')
        .next()
        .and_then(|u| u.rsplit('/').next())
        .unwrap_or_default();
    assert!(
        db_name.contains("test"),
        "refusing to run against a non-test database"
    );
    let db = NodeDb::connect_isolated_test_db(&url, "payouts").await;
    db.migrate().await.expect("migrate scratch db");
    let pool = db.test_pool().clone();
    sqlx::query("TRUNCATE foundation_payouts, projects, users, tenants CASCADE")
        .execute(&pool)
        .await
        .expect("truncate scratch db");

    let (tenant, project) = (Uuid::new_v4(), Uuid::new_v4());
    let (maker_user, checker_user) = (Uuid::new_v4(), Uuid::new_v4());
    sqlx::query("INSERT INTO tenants (id, name, mode) VALUES ($1,'payouts','hybrid')")
        .bind(tenant)
        .execute(&pool)
        .await
        .expect("tenant");
    for (user, email, role) in [
        (maker_user, "maker@test.local", "operator_admin"),
        (checker_user, "checker@test.local", "merchant_admin"),
    ] {
        sqlx::query(
            "INSERT INTO users (id, tenant_id, email, password_hash, role) \
             VALUES ($1,$2,$3,'test-hash',$4)",
        )
        .bind(user)
        .bind(tenant)
        .bind(email)
        .bind(role)
        .execute(&pool)
        .await
        .expect("user");
    }
    sqlx::query(
        "INSERT INTO projects (id, tenant_id, name, recipient_address, api_key_hash) \
         VALUES ($1,$2,'payouts','0x4444444444444444444444444444444444444444','test-hash')",
    )
    .bind(project)
    .bind(tenant)
    .execute(&pool)
    .await
    .expect("project");

    let maker_actor = PayoutActor {
        user: maker_user,
        tenant,
        project,
    };
    let checker_actor = PayoutActor {
        user: checker_user,
        tenant,
        project,
    };
    let outsider = PayoutActor {
        user: checker_user,
        tenant: Uuid::new_v4(),
        project,
    };
    let input = CreatePayoutInput {
        recipient_address: "0xde0b295669a9fd93d5f28d9ec85e40f4cb697bae".to_string(),
        ..valid_input()
    };

    // Mainnet is refused before any row exists.
    let mainnet = CreatePayoutInput {
        chain_id: 8453,
        ..input.clone()
    };
    assert_eq!(
        db.create_payout(&maker_actor, &mainnet, Uuid::new_v4(), now())
            .await,
        Err(PayoutError::ChainNotTestnet { chain_id: 8453 })
    );
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM foundation_payouts")
        .fetch_one(&pool)
        .await
        .expect("count rows");
    assert_eq!(count, 0, "a refused create must add no row");

    // Create lands in the table; the database read-back carries
    // the checksum and timestamp columns.
    let created = db
        .create_payout(&maker_actor, &input, Uuid::new_v4(), now())
        .await
        .expect("create draft in db");
    assert_eq!(
        created.recipient_checksum(),
        "0xde0B295669a9FD93d5F28D9Ec85E40f4cb697BAe"
    );
    assert_eq!(created.status(), PayoutStatus::Draft);
    let row = sqlx::query(
        "SELECT recipient_checksum, created_at, approved_at, otp_code_hash, tx_hash \
         FROM foundation_payouts WHERE id = $1",
    )
    .bind(created.id())
    .fetch_one(&pool)
    .await
    .expect("read raw row");
    assert_eq!(
        row.get::<String, _>("recipient_checksum"),
        created.recipient_checksum()
    );
    assert_eq!(
        row.get::<OffsetDateTime, _>("created_at"),
        created.created_at()
    );
    assert_eq!(row.get::<Option<OffsetDateTime>, _>("approved_at"), None);
    assert_eq!(row.get::<Option<String>, _>("otp_code_hash"), None);
    assert_eq!(row.get::<Option<String>, _>("tx_hash"), None);

    // The same idempotency key for the same tenant conflicts.
    assert_eq!(
        db.create_payout(&maker_actor, &input, Uuid::new_v4(), now())
            .await,
        Err(PayoutError::IdempotencyConflict)
    );
    assert_eq!(db.list_payouts(&maker_actor).await.expect("list").len(), 1);

    // Cross-tenant reads are refused; the outsider lists nothing.
    assert_eq!(
        db.get_payout(&outsider, created.id()).await,
        Err(PayoutError::CrossTenant)
    );
    assert!(db.list_payouts(&outsider).await.expect("list").is_empty());

    // Issue a code: only its hash is stored, never the code.
    let issued = db
        .issue_payout_otp(&maker_actor, created.id(), b"entropy-db", now())
        .await
        .expect("issue otp in db");
    let row = sqlx::query(
        "SELECT otp_code_hash, otp_expires_at, otp_used_at FROM foundation_payouts WHERE id = $1",
    )
    .bind(created.id())
    .fetch_one(&pool)
    .await
    .expect("read otp row");
    let stored_hash = row.get::<String, _>("otp_code_hash");
    assert_ne!(
        stored_hash, issued.code,
        "the plaintext code is never stored"
    );
    assert_eq!(stored_hash.len(), 64, "a SHA-256 hex hash is stored");
    assert_eq!(
        row.get::<OffsetDateTime, _>("otp_expires_at"),
        issued.expires_at
    );
    assert_eq!(row.get::<Option<OffsetDateTime>, _>("otp_used_at"), None);

    // Maker cannot approve; a wrong code and a cross-tenant
    // attempt change nothing; the checker approving with the
    // right code is recorded exactly once.
    assert_eq!(
        db.approve_payout(&maker_actor, created.id(), &issued.code, now())
            .await,
        Err(PayoutError::SelfApproval)
    );
    assert_eq!(
        db.approve_payout(
            &checker_actor,
            created.id(),
            &wrong_code_for(&issued.code),
            now()
        )
        .await,
        Err(PayoutError::InvalidOtp)
    );
    assert_eq!(
        db.approve_payout(&outsider, created.id(), &issued.code, now())
            .await,
        Err(PayoutError::CrossTenant)
    );
    let still_draft = db
        .get_payout(&maker_actor, created.id())
        .await
        .expect("read back draft");
    assert_eq!(still_draft.status(), PayoutStatus::Draft);
    assert_eq!(still_draft.approver_user_id(), None);
    assert_eq!(still_draft.approved_at(), None);

    let approved = db
        .approve_payout(&checker_actor, created.id(), &issued.code, now())
        .await
        .expect("checker approves in db");
    assert_eq!(approved.status(), PayoutStatus::Approved);
    assert_eq!(approved.approver_user_id(), Some(checker_user));
    assert_eq!(approved.approved_at(), Some(now()));
    let row = sqlx::query(
        "SELECT status, approver_user_id, approved_at, otp_used_at \
         FROM foundation_payouts WHERE id = $1",
    )
    .bind(created.id())
    .fetch_one(&pool)
    .await
    .expect("read approved row");
    assert_eq!(row.get::<String, _>("status"), "approved");
    assert_eq!(
        row.get::<Option<Uuid>, _>("approver_user_id"),
        Some(checker_user)
    );
    assert_eq!(
        row.get::<Option<OffsetDateTime>, _>("otp_used_at"),
        Some(now()),
        "the code's single use is recorded in the row"
    );

    // Replay of the same code is refused; submit stays honest.
    assert_eq!(
        db.approve_payout(&checker_actor, created.id(), &issued.code, now())
            .await,
        Err(PayoutError::InvalidTransition)
    );
    assert_eq!(
        db.submit_payout(&checker_actor, created.id()).await,
        Err(PayoutError::NotSubmitted)
    );
    let stored = db
        .get_payout(&maker_actor, created.id())
        .await
        .expect("read back approved");
    assert_eq!(stored.status(), PayoutStatus::Approved);
    assert_eq!(stored.tx_hash(), None, "no hash may be invented");
}
