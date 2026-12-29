//! State-machine proofs for the off-ramp driver: a scripted
//! stub venue and an in-memory store. The live venue leg is
//! parked (see the design); these tests prove the machine's
//! rules — one stage per pass, proof before movement, halt
//! in place, no invented amounts.

use std::collections::{HashMap, VecDeque};
use std::str::FromStr;
use std::sync::{Arc, Mutex};

use rust_decimal::Decimal;
use uuid::Uuid;

use super::*;
use crate::exchange_conversion::{
    ConversionOrder, ConversionRequest, DepositAddress, DepositStatus, ExchangeClient,
    ExchangeDeposit, ExchangeEnvironment, ExchangeError, FiatWithdrawal, FiatWithdrawalRequest,
    OrderStatus, SellQuote, SellRequest, WithdrawalStatus,
};

fn dec(text: &str) -> Decimal {
    Decimal::from_str(text).expect("decimal")
}

// ── In-memory store ─────────────────────────────────────

#[derive(Clone, Default)]
struct MemoryStore {
    jobs: Arc<Mutex<HashMap<Uuid, OfframpJob>>>,
    audit: Arc<Mutex<Vec<(Uuid, String)>>>,
}

impl MemoryStore {
    fn audit_actions(&self) -> Vec<String> {
        self.audit
            .lock()
            .expect("audit lock")
            .iter()
            .map(|(_, action)| action.clone())
            .collect()
    }
}

impl OfframpStore for MemoryStore {
    async fn create_job(&self, job: &OfframpJob) -> Result<(), OfframpError> {
        self.jobs
            .lock()
            .expect("jobs lock")
            .insert(job.id, job.clone());
        Ok(())
    }

    async fn job(&self, id: Uuid) -> Result<Option<OfframpJob>, OfframpError> {
        Ok(self.jobs.lock().expect("jobs lock").get(&id).cloned())
    }

    async fn save_job(&self, job: &OfframpJob) -> Result<(), OfframpError> {
        self.jobs
            .lock()
            .expect("jobs lock")
            .insert(job.id, job.clone());
        Ok(())
    }

    async fn audit(
        &self,
        tenant_id: Uuid,
        action: &str,
        _details: serde_json::Value,
    ) -> Result<(), OfframpError> {
        self.audit
            .lock()
            .expect("audit lock")
            .push((tenant_id, action.to_string()));
        Ok(())
    }
}

// ── Scripted venue ──────────────────────────────────────

#[derive(Clone, Default)]
struct StubVenue {
    deposit_address: Arc<Mutex<Option<Result<DepositAddress, ExchangeError>>>>,
    deposits: Arc<Mutex<VecDeque<Option<ExchangeDeposit>>>>,
    quote: Arc<Mutex<Option<SellQuote>>>,
    sell_order: Arc<Mutex<Option<Result<ConversionOrder, ExchangeError>>>>,
    order_statuses: Arc<Mutex<VecDeque<ConversionOrder>>>,
    withdrawal: Arc<Mutex<Option<Result<FiatWithdrawal, ExchangeError>>>>,
    withdrawal_statuses: Arc<Mutex<VecDeque<FiatWithdrawal>>>,
    sell_requests: Arc<Mutex<Vec<SellRequest>>>,
    withdrawal_requests: Arc<Mutex<Vec<FiatWithdrawalRequest>>>,
}

impl StubVenue {
    fn happy() -> Self {
        let venue = Self::default();
        *venue.deposit_address.lock().expect("lock") = Some(Ok(DepositAddress {
            address: "0xEXCHANGEDEPOSIT".to_string(),
            network: "bsc".to_string(),
            memo: None,
        }));
        *venue.quote.lock().expect("lock") = Some(SellQuote {
            rate: dec("3.6725"),
            expected_fiat: dec("367.25"),
            fee_estimate: Some(dec("2.76")),
        });
        venue
            .deposits
            .lock()
            .expect("lock")
            .push_back(Some(ExchangeDeposit {
                deposit_id: "dep-1".to_string(),
                status: DepositStatus::Credited,
                credited_amount: Some(dec("100.00")),
            }));
        *venue.sell_order.lock().expect("lock") = Some(Ok(ConversionOrder {
            order_id: "sell-1".to_string(),
            status: OrderStatus::Placed,
            filled_amount: None,
            gross_fiat: None,
            trading_fee_fiat: None,
            net_fiat: None,
        }));
        venue
            .order_statuses
            .lock()
            .expect("lock")
            .push_back(ConversionOrder {
                order_id: "sell-1".to_string(),
                status: OrderStatus::Filled,
                filled_amount: Some(dec("100.00")),
                gross_fiat: Some(dec("367.25")),
                trading_fee_fiat: Some(dec("2.76")),
                net_fiat: Some(dec("364.49")),
            });
        *venue.withdrawal.lock().expect("lock") = Some(Ok(FiatWithdrawal {
            withdrawal_id: "wd-1".to_string(),
            status: WithdrawalStatus::Requested,
            amount: dec("364.49"),
            fee: Some(dec("25.00")),
        }));
        venue
            .withdrawal_statuses
            .lock()
            .expect("lock")
            .push_back(FiatWithdrawal {
                withdrawal_id: "wd-1".to_string(),
                status: WithdrawalStatus::Completed,
                amount: dec("364.49"),
                fee: Some(dec("25.00")),
            });
        venue
    }
}

impl ExchangeClient for StubVenue {
    fn environment(&self) -> ExchangeEnvironment {
        ExchangeEnvironment::TestFixtures
    }

    async fn place_conversion(
        &self,
        _request: &ConversionRequest,
    ) -> Result<ConversionOrder, ExchangeError> {
        Err(ExchangeError::Transport("not used".to_string()))
    }

    async fn order_status(&self, _order_id: &str) -> Result<ConversionOrder, ExchangeError> {
        self.order_statuses
            .lock()
            .expect("lock")
            .pop_front()
            .ok_or_else(|| ExchangeError::Transport("no scripted order status".to_string()))
    }

    async fn deposit_address(
        &self,
        _asset: &str,
        _network: &str,
    ) -> Result<DepositAddress, ExchangeError> {
        self.deposit_address
            .lock()
            .expect("lock")
            .take()
            .expect("scripted deposit address")
    }

    async fn deposit_by_tx(
        &self,
        _tx_hash: &str,
    ) -> Result<Option<ExchangeDeposit>, ExchangeError> {
        Ok(self
            .deposits
            .lock()
            .expect("lock")
            .pop_front()
            .unwrap_or(None))
    }

    async fn quote_sell(&self, _request: &SellRequest) -> Result<Option<SellQuote>, ExchangeError> {
        Ok(self.quote.lock().expect("lock").clone())
    }

    async fn place_sell(&self, request: &SellRequest) -> Result<ConversionOrder, ExchangeError> {
        self.sell_requests
            .lock()
            .expect("lock")
            .push(request.clone());
        self.sell_order
            .lock()
            .expect("lock")
            .take()
            .expect("scripted sell order")
    }

    async fn request_fiat_withdrawal(
        &self,
        request: &FiatWithdrawalRequest,
    ) -> Result<FiatWithdrawal, ExchangeError> {
        self.withdrawal_requests
            .lock()
            .expect("lock")
            .push(request.clone());
        self.withdrawal
            .lock()
            .expect("lock")
            .take()
            .expect("scripted withdrawal")
    }

    async fn fiat_withdrawal_status(
        &self,
        _withdrawal_id: &str,
    ) -> Result<FiatWithdrawal, ExchangeError> {
        self.withdrawal_statuses
            .lock()
            .expect("lock")
            .pop_front()
            .ok_or_else(|| ExchangeError::Transport("no scripted withdrawal status".to_string()))
    }
}

// ── Verifier ────────────────────────────────────────────

#[derive(Clone, Default)]
struct StubVerifier {
    confirmed: Arc<Mutex<bool>>,
}

impl TransferVerifier for StubVerifier {
    async fn transfer_confirmed(
        &self,
        _chain_id: u64,
        _tx_hash: &str,
    ) -> Result<bool, OfframpError> {
        Ok(*self.confirmed.lock().expect("lock"))
    }
}

// ── Harness ─────────────────────────────────────────────

type TestDriver = OfframpDriver<StubVenue, MemoryStore, StubVerifier>;

struct Harness {
    driver: TestDriver,
    venue: StubVenue,
    store: MemoryStore,
    verifier: StubVerifier,
}

fn harness(venue: StubVenue) -> Harness {
    let store = MemoryStore::default();
    let verifier = StubVerifier::default();
    let driver = OfframpDriver::new(venue.clone(), store.clone(), verifier.clone());
    Harness {
        driver,
        venue,
        store,
        verifier,
    }
}

fn create_input() -> CreateJob {
    CreateJob {
        id: Uuid::new_v4(),
        tenant_id: Uuid::new_v4(),
        project_id: Uuid::new_v4(),
        connection: ConnectionSnapshot {
            id: Uuid::new_v4(),
            fiat_currency: "AED".to_string(),
            sell_rule: SellRule::Market,
            exchange_bank_id: "bank-7".to_string(),
        },
        wallet_entry_id: "wallet-1".to_string(),
        wallet_address: "0xPARTYWALLET".to_string(),
        chain_id: 56,
        asset: "USDT".to_string(),
        network: "bsc".to_string(),
        decimals: 6,
        amount_minor: 100_000_000,
        actor: "merchant@example.test".to_string(),
    }
}

async fn credited_job(h: &Harness) -> OfframpJob {
    let (job, _call) = h
        .driver
        .create_job(create_input(), 1_000)
        .await
        .expect("create");
    let job = h
        .driver
        .submit_transfer(job.id, "0xTXHASH", "merchant@example.test", 1_010)
        .await
        .expect("submit");
    *h.verifier.confirmed.lock().expect("lock") = true;
    let (job, outcome) = h.driver.advance(job.id, 1_020).await.expect("advance");
    assert_eq!(outcome, AdvanceOutcome::Advanced(JobStage::Credited));
    job
}

// ── Tests ───────────────────────────────────────────────

#[tokio::test]
async fn happy_path_runs_every_stage_on_proof() {
    let h = harness(StubVenue::happy());
    let (job, call) = h
        .driver
        .create_job(create_input(), 1_000)
        .await
        .expect("create");
    assert_eq!(job.stage, JobStage::AwaitingTransfer);
    assert_eq!(job.estimate_rate, Some(dec("3.6725")));
    assert_eq!(job.estimate_fiat_minor, Some(36_725));
    assert_eq!(job.estimate_fee_minor, Some(276));
    assert_eq!(call.to, "0xEXCHANGEDEPOSIT");
    assert_eq!(call.wallet_address, "0xPARTYWALLET");
    assert_eq!(call.amount_minor, 100_000_000);

    // Advancing before the signature does nothing.
    let (job, outcome) = h.driver.advance(job.id, 1_005).await.expect("advance");
    assert_eq!(outcome, AdvanceOutcome::NoChange);
    assert_eq!(job.stage, JobStage::AwaitingTransfer);

    let job = h
        .driver
        .submit_transfer(job.id, "0xTXHASH", "merchant@example.test", 1_010)
        .await
        .expect("submit");
    assert_eq!(job.stage, JobStage::TransferSubmitted);

    // Receipt unconfirmed: no movement, even though the
    // venue would credit. Both proofs are required.
    let (job, outcome) = h.driver.advance(job.id, 1_020).await.expect("advance");
    assert_eq!(outcome, AdvanceOutcome::NoChange);
    assert_eq!(job.stage, JobStage::TransferSubmitted);

    *h.verifier.confirmed.lock().expect("lock") = true;
    let (job, outcome) = h.driver.advance(job.id, 1_030).await.expect("advance");
    assert_eq!(outcome, AdvanceOutcome::Advanced(JobStage::Credited));
    assert_eq!(job.credited_amount_minor, Some(100_000_000));
    assert_eq!(job.exchange_deposit_id.as_deref(), Some("dep-1"));

    let (job, outcome) = h.driver.advance(job.id, 1_040).await.expect("advance");
    assert_eq!(outcome, AdvanceOutcome::Advanced(JobStage::SellPlaced));
    assert_eq!(job.sell_order_id.as_deref(), Some("sell-1"));
    let sells = h.venue.sell_requests.lock().expect("lock");
    assert_eq!(sells.len(), 1);
    assert_eq!(sells[0].amount, dec("100.00"));
    drop(sells);

    let (job, outcome) = h.driver.advance(job.id, 1_050).await.expect("advance");
    assert_eq!(outcome, AdvanceOutcome::Advanced(JobStage::Sold));
    assert_eq!(job.gross_fiat_minor, Some(36_725));
    assert_eq!(job.trading_fee_fiat_minor, Some(276));
    assert_eq!(job.net_fiat_minor, Some(36_449));

    let (job, outcome) = h.driver.advance(job.id, 1_060).await.expect("advance");
    assert_eq!(
        outcome,
        AdvanceOutcome::Advanced(JobStage::WithdrawalRequested)
    );
    assert_eq!(job.withdrawal_id.as_deref(), Some("wd-1"));
    assert_eq!(job.withdrawal_fee_fiat_minor, Some(2_500));
    let withdrawals = h.venue.withdrawal_requests.lock().expect("lock");
    assert_eq!(withdrawals.len(), 1);
    // The withdrawal named ONLY the registered bank account
    // and the net fiat from the venue's fill report.
    assert_eq!(withdrawals[0].bank_account_id, "bank-7");
    assert_eq!(withdrawals[0].amount, dec("364.49"));
    drop(withdrawals);

    let (job, outcome) = h.driver.advance(job.id, 1_070).await.expect("advance");
    assert_eq!(outcome, AdvanceOutcome::Advanced(JobStage::Completed));
    assert_eq!(job.final_fiat_minor, Some(36_449 - 2_500));
    assert!(job.is_terminal());

    assert_eq!(
        h.store.audit_actions(),
        vec![
            "offramp.job.created",
            "offramp.job.transfer_submitted",
            "offramp.job.credited",
            "offramp.job.sell_placed",
            "offramp.job.sold",
            "offramp.job.withdrawal_requested",
            "offramp.job.completed",
        ]
    );
}

#[tokio::test]
async fn deposit_rejection_halts_in_the_transfer_stage() {
    let venue = StubVenue::happy();
    venue.deposits.lock().expect("lock").clear();
    venue
        .deposits
        .lock()
        .expect("lock")
        .push_back(Some(ExchangeDeposit {
            deposit_id: "dep-9".to_string(),
            status: DepositStatus::Rejected,
            credited_amount: None,
        }));
    let h = harness(venue);
    let (job, _call) = h
        .driver
        .create_job(create_input(), 1_000)
        .await
        .expect("create");
    let job = h
        .driver
        .submit_transfer(job.id, "0xTXHASH", "merchant@example.test", 1_010)
        .await
        .expect("submit");
    *h.verifier.confirmed.lock().expect("lock") = true;
    let (job, outcome) = h.driver.advance(job.id, 1_020).await.expect("advance");
    assert_eq!(outcome, AdvanceOutcome::Halted(JobStage::TransferSubmitted));
    assert_eq!(job.failed_stage, Some(JobStage::TransferSubmitted));
    assert!(job
        .failure_reason
        .as_deref()
        .is_some_and(|r| r.contains("rejected")));
    // A halted job never moves again.
    let (job, outcome) = h.driver.advance(job.id, 1_030).await.expect("advance");
    assert_eq!(outcome, AdvanceOutcome::NoChange);
    assert_eq!(job.stage, JobStage::TransferSubmitted);
    assert_eq!(
        h.store.audit_actions().last().map(String::as_str),
        Some("offramp.job.failed")
    );
}

#[tokio::test]
async fn credited_difference_is_recorded_and_sold_as_credited() {
    let venue = StubVenue::happy();
    venue.deposits.lock().expect("lock").clear();
    venue
        .deposits
        .lock()
        .expect("lock")
        .push_back(Some(ExchangeDeposit {
            deposit_id: "dep-2".to_string(),
            status: DepositStatus::Credited,
            credited_amount: Some(dec("99.50")),
        }));
    let h = harness(venue);
    let job = credited_job(&h).await;
    assert_eq!(job.credited_amount_minor, Some(99_500_000));
    let (_job, outcome) = h.driver.advance(job.id, 1_030).await.expect("advance");
    assert_eq!(outcome, AdvanceOutcome::Advanced(JobStage::SellPlaced));
    let sells = h.venue.sell_requests.lock().expect("lock");
    assert_eq!(sells[0].amount, dec("99.50"));
}

#[tokio::test]
async fn unfilled_limit_order_stays_placed_and_visible() {
    let venue = StubVenue::happy();
    venue.order_statuses.lock().expect("lock").clear();
    venue
        .order_statuses
        .lock()
        .expect("lock")
        .push_back(ConversionOrder {
            order_id: "sell-1".to_string(),
            status: OrderStatus::Placed,
            filled_amount: None,
            gross_fiat: None,
            trading_fee_fiat: None,
            net_fiat: None,
        });
    let h = harness(venue);
    let job = credited_job(&h).await;
    let (job, _) = h.driver.advance(job.id, 1_030).await.expect("advance");
    let (job, outcome) = h.driver.advance(job.id, 1_040).await.expect("advance");
    assert_eq!(outcome, AdvanceOutcome::NoChange);
    assert_eq!(job.stage, JobStage::SellPlaced);
    assert_eq!(job.failed_stage, None);
}

#[tokio::test]
async fn filled_order_without_fiat_amounts_halts_not_guesses() {
    let venue = StubVenue::happy();
    venue.order_statuses.lock().expect("lock").clear();
    venue
        .order_statuses
        .lock()
        .expect("lock")
        .push_back(ConversionOrder {
            order_id: "sell-1".to_string(),
            status: OrderStatus::Filled,
            filled_amount: Some(dec("100.00")),
            gross_fiat: None,
            trading_fee_fiat: None,
            net_fiat: None,
        });
    let h = harness(venue);
    let job = credited_job(&h).await;
    let (job, _) = h.driver.advance(job.id, 1_030).await.expect("advance");
    let (job, outcome) = h.driver.advance(job.id, 1_040).await.expect("advance");
    assert_eq!(outcome, AdvanceOutcome::Halted(JobStage::SellPlaced));
    assert_eq!(job.failed_stage, Some(JobStage::SellPlaced));
    assert!(job.gross_fiat_minor.is_none());
}

#[tokio::test]
async fn sell_rejection_and_withdrawal_rejection_halt_in_place() {
    // Sell rejected.
    let venue = StubVenue::happy();
    venue.order_statuses.lock().expect("lock").clear();
    venue
        .order_statuses
        .lock()
        .expect("lock")
        .push_back(ConversionOrder {
            order_id: "sell-1".to_string(),
            status: OrderStatus::Rejected,
            filled_amount: None,
            gross_fiat: None,
            trading_fee_fiat: None,
            net_fiat: None,
        });
    let h = harness(venue);
    let job = credited_job(&h).await;
    let (job, _) = h.driver.advance(job.id, 1_030).await.expect("advance");
    let (job, outcome) = h.driver.advance(job.id, 1_040).await.expect("advance");
    assert_eq!(outcome, AdvanceOutcome::Halted(JobStage::SellPlaced));
    assert_eq!(job.stage, JobStage::SellPlaced);

    // Withdrawal rejected.
    let venue = StubVenue::happy();
    venue.withdrawal_statuses.lock().expect("lock").clear();
    venue
        .withdrawal_statuses
        .lock()
        .expect("lock")
        .push_back(FiatWithdrawal {
            withdrawal_id: "wd-1".to_string(),
            status: WithdrawalStatus::Rejected,
            amount: dec("364.49"),
            fee: None,
        });
    let h = harness(venue);
    let job = credited_job(&h).await;
    let (job, _) = h.driver.advance(job.id, 1_030).await.expect("advance");
    let (job, _) = h.driver.advance(job.id, 1_040).await.expect("advance");
    let (job, _) = h.driver.advance(job.id, 1_050).await.expect("advance");
    let (job, outcome) = h.driver.advance(job.id, 1_060).await.expect("advance");
    assert_eq!(
        outcome,
        AdvanceOutcome::Halted(JobStage::WithdrawalRequested)
    );
    assert_eq!(job.net_fiat_minor, Some(36_449));
    assert!(job.final_fiat_minor.is_none());
}

#[tokio::test]
async fn click_fails_cleanly_when_the_venue_gives_no_address() {
    let venue = StubVenue::default();
    *venue.deposit_address.lock().expect("lock") =
        Some(Err(ExchangeError::Transport("venue down".to_string())));
    let h = harness(venue);
    let result = h.driver.create_job(create_input(), 1_000).await;
    assert!(result.is_err());
    assert!(h.store.jobs.lock().expect("lock").is_empty());
    assert!(h.store.audit_actions().is_empty());
}

#[tokio::test]
async fn transfer_cannot_be_submitted_twice() {
    let h = harness(StubVenue::happy());
    let (job, _call) = h
        .driver
        .create_job(create_input(), 1_000)
        .await
        .expect("create");
    let job = h
        .driver
        .submit_transfer(job.id, "0xTXHASH", "merchant@example.test", 1_010)
        .await
        .expect("submit");
    let again = h
        .driver
        .submit_transfer(job.id, "0xOTHER", "merchant@example.test", 1_020)
        .await;
    assert!(matches!(again, Err(OfframpError::Invalid(_))));
}
