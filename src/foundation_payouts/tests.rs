use super::*;

const NOW: i64 = 1_700_000_000;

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

fn book_with_draft() -> (PayoutBook, Payout) {
    let mut book = PayoutBook::new();
    let payout = book
        .create(&maker(), &valid_input(), Uuid::from_u128(7), NOW)
        .expect("valid draft");
    (book, payout)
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
        let mut book = PayoutBook::new();
        let input = CreatePayoutInput {
            chain_id,
            ..valid_input()
        };
        let result = book.create(&maker(), &input, Uuid::from_u128(7), NOW);
        assert_eq!(
            result,
            Err(PayoutError::ChainNotTestnet { chain_id }),
            "chain {chain_id} must be refused"
        );
        assert!(
            book.list(&maker()).is_empty(),
            "refused create must add no record"
        );
    }
    for chain_id in [84532_i64, 97] {
        let mut book = PayoutBook::new();
        let input = CreatePayoutInput {
            chain_id,
            ..valid_input()
        };
        assert!(
            book.create(&maker(), &input, Uuid::from_u128(7), NOW)
                .is_ok(),
            "testnet {chain_id} must be accepted"
        );
    }
}

#[test]
fn invalid_amounts_and_addresses_are_refused() {
    for amount in ["0", "-5", "1.5", "", "abc"] {
        let mut book = PayoutBook::new();
        let input = CreatePayoutInput {
            amount: amount.to_string(),
            ..valid_input()
        };
        assert!(
            matches!(
                book.create(&maker(), &input, Uuid::from_u128(7), NOW),
                Err(PayoutError::Validation(_))
            ),
            "amount {amount:?} must be refused"
        );
        assert_eq!(book.list(&maker()).len(), 0);
    }
    for address in [
        "not-an-address",
        "0x1234",
        "2000000000000000000000000000000000000002",
    ] {
        let mut book = PayoutBook::new();
        let input = CreatePayoutInput {
            recipient_address: address.to_string(),
            ..valid_input()
        };
        assert!(
            matches!(
                book.create(&maker(), &input, Uuid::from_u128(7), NOW),
                Err(PayoutError::Validation(_))
            ),
            "address {address:?} must be refused"
        );
    }
}

#[test]
fn maker_cannot_approve_own_payout() {
    let (mut book, payout) = book_with_draft();
    let issued = book
        .issue_otp(&maker(), payout.id(), b"entropy-a", NOW)
        .expect("issue");
    let result = book.approve(&maker(), payout.id(), &issued.code, NOW);
    assert_eq!(result, Err(PayoutError::SelfApproval));
    let stored = book.get(&maker(), payout.id()).expect("read back");
    assert_eq!(stored.status(), PayoutStatus::Draft);
    assert_eq!(stored.approver_user_id(), None);
}

#[test]
fn wrong_otp_is_refused_and_right_otp_approves_exactly_once() {
    let (mut book, payout) = book_with_draft();
    let issued = book
        .issue_otp(&maker(), payout.id(), b"entropy-b", NOW)
        .expect("issue");
    assert_eq!(issued.code.len(), 6);
    assert!(issued.code.bytes().all(|byte| byte.is_ascii_digit()));

    let wrong = wrong_code_for(&issued.code);
    assert_eq!(
        book.approve(&checker(), payout.id(), &wrong, NOW),
        Err(PayoutError::InvalidOtp),
        "a wrong code must never be accepted"
    );
    let stored = book.get(&maker(), payout.id()).expect("read back");
    assert_eq!(stored.status(), PayoutStatus::Draft);
    assert_eq!(stored.approver_user_id(), None);

    let approved = book
        .approve(&checker(), payout.id(), &issued.code, NOW)
        .expect("right code approves");
    assert_eq!(approved.status(), PayoutStatus::Approved);
    assert_eq!(approved.approver_user_id(), Some(checker().user));

    // Single use + state: the same code cannot approve again.
    assert_eq!(
        book.approve(&checker(), payout.id(), &issued.code, NOW),
        Err(PayoutError::InvalidTransition)
    );
}

#[test]
fn otp_is_single_use_at_challenge_level_and_expires() {
    let (mut challenge, issued) = OtpChallenge::issue(Uuid::from_u128(7), b"entropy-c", NOW);
    assert_eq!(
        challenge.verify(&wrong_code_for(&issued.code), NOW),
        Err(PayoutError::InvalidOtp)
    );
    assert!(!challenge.used, "wrong code must not burn the challenge");
    assert_eq!(challenge.verify(&issued.code, NOW), Ok(()));
    assert!(challenge.used);
    assert_eq!(
        challenge.verify(&issued.code, NOW),
        Err(PayoutError::OtpAlreadyUsed),
        "replay must be refused"
    );

    let (mut expired, issued) = OtpChallenge::issue(Uuid::from_u128(8), b"entropy-d", NOW);
    assert_eq!(
        expired.verify(&issued.code, NOW + OTP_TTL_SECS + 1),
        Err(PayoutError::OtpExpired)
    );
}

#[test]
fn cross_tenant_calls_are_refused_before_any_mutation() {
    let (mut book, payout) = book_with_draft();
    let issued = book
        .issue_otp(&maker(), payout.id(), b"entropy-e", NOW)
        .expect("issue");
    let before = book.get(&maker(), payout.id()).expect("read back");

    assert_eq!(
        book.approve(&other_tenant(), payout.id(), &issued.code, NOW),
        Err(PayoutError::CrossTenant)
    );
    assert_eq!(
        book.issue_otp(&other_tenant(), payout.id(), b"entropy-x", NOW),
        Err(PayoutError::CrossTenant)
    );
    assert_eq!(
        book.submit(&other_tenant(), payout.id()),
        Err(PayoutError::CrossTenant)
    );
    assert_eq!(
        book.get(&other_tenant(), payout.id()),
        Err(PayoutError::CrossTenant)
    );
    assert_eq!(book.list(&other_tenant()).len(), 0);

    let after = book.get(&maker(), payout.id()).expect("read back");
    assert_eq!(before, after, "cross-tenant calls must mutate nothing");
    assert_eq!(after.status(), PayoutStatus::Draft);
    // The real approver can still use the original code: the
    // cross-tenant attempt did not burn it.
    assert!(book
        .approve(&checker(), payout.id(), &issued.code, NOW)
        .is_ok());
}

#[test]
fn submit_never_invents_a_transaction_hash() {
    let (mut book, payout) = book_with_draft();
    // Draft cannot be submitted at all.
    assert_eq!(
        book.submit(&maker(), payout.id()),
        Err(PayoutError::InvalidTransition)
    );
    let issued = book
        .issue_otp(&maker(), payout.id(), b"entropy-f", NOW)
        .expect("issue");
    book.approve(&checker(), payout.id(), &issued.code, NOW)
        .expect("approve");

    assert_eq!(
        book.submit(&checker(), payout.id()),
        Err(PayoutError::NotSubmitted),
        "with no chain submitter wired, submit must refuse honestly"
    );
    let stored = book.get(&maker(), payout.id()).expect("read back");
    assert_eq!(stored.status(), PayoutStatus::Approved);
    assert_eq!(stored.tx_hash(), None, "no hash may be invented");
}

#[test]
fn duplicate_idempotency_key_is_refused_for_same_tenant_only() {
    let (mut book, _payout) = book_with_draft();
    assert_eq!(
        book.create(&maker(), &valid_input(), Uuid::from_u128(8), NOW),
        Err(PayoutError::IdempotencyConflict)
    );
    assert_eq!(book.list(&maker()).len(), 1);
    let other = PayoutActor {
        tenant: Uuid::from_u128(42),
        ..maker()
    };
    assert!(
        book.create(&other, &valid_input(), Uuid::from_u128(9), NOW)
            .is_ok(),
        "same key in another tenant is a different payout"
    );
}
