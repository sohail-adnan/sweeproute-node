//! MVP2 fiat boundary (operator-level fiat, UPI first), feature
//! `fiat`, off by default.
//!
//! Fiat collection and payout belong to the operator, who is the
//! custodian under its own local law; the cloud control plane stays
//! stablecoin-only and never touches fiat. This module is the
//! node's pure boundary for that: webhook verification, checked
//! money arithmetic and a clearly-labelled sandbox provider.
//!
//! Defects in the earlier lane code that this rewrite removes:
//! - Webhook "verification" compared the signature against the raw
//!   secret itself (`signature == secret`), so anyone who learned
//!   the secret's *format* could forge webhooks and the payload was
//!   never authenticated. Verification is now HMAC-SHA256 over the
//!   payload with the `hmac`/`sha2` libraries, compared in constant
//!   time by `Mac::verify_slice`.
//! - The UPI sandbox reported fabricated `Completed` statuses with
//!   invented amounts for any transaction id. The sandbox ledger
//!   below only ever returns what was actually recorded in it,
//!   starts every transaction as `SandboxPending`, and answers
//!   `NotFound` for unknown ids. A sandbox status is never a real
//!   settlement status: the type itself says so.
//! - Dead code (a no-op failure-mode builder, unused provider
//!   plumbing) is gone; everything here is reachable and tested.
//!
//! Known placeholder secrets fail closed: an empty secret, a short
//! secret, or a value from the placeholder deny-list is rejected
//! before any verification is attempted, so a misconfigured node
//! accepts nothing instead of everything.

use crate::sepa_rail::OperatorAttestation;
use hmac::{Hmac, Mac};
use sha2::Sha256;
use std::collections::HashMap;

pub mod egypt;
pub mod europe;
pub mod gulf;
pub mod khqr;
pub mod spei;
pub mod upi;

type HmacSha256 = Hmac<Sha256>;

/// Minimum accepted webhook-secret length. Anything shorter is
/// treated as a placeholder and fails closed.
pub const MIN_WEBHOOK_SECRET_LEN: usize = 16;

/// Placeholder secret values that must never authenticate a
/// webhook, however they were configured. Compared case-insensitively
/// after trimming.
const PLACEHOLDER_SECRETS: &[&str] = &[
    "test-secret",
    "test_secret",
    "webhook-secret",
    "changeme",
    "change-me",
    "secret",
    "placeholder",
    "mock-secret",
    "sandbox-secret",
];

/// Whether a webhook secret is usable at all. Shared by every
/// verification entry point so the fail-closed rule cannot drift.
fn secret_is_usable(secret: &str) -> bool {
    let trimmed = secret.trim();
    trimmed.len() >= MIN_WEBHOOK_SECRET_LEN
        && !PLACEHOLDER_SECRETS
            .iter()
            .any(|known| trimmed.eq_ignore_ascii_case(known))
}

/// Verify a fiat provider webhook.
///
/// The expected header shape is `sha256=<hex HMAC-SHA256 of the raw
/// payload>`, keyed with the provider webhook secret held by the
/// operator. Returns `true` only for an exact match under a usable
/// secret; every other input returns `false`, including the old
/// broken scheme where the signature was the secret itself.
#[must_use]
pub fn verify_fiat_webhook(secret: &str, payload: &[u8], signature_header: &str) -> bool {
    if !secret_is_usable(secret) {
        return false;
    }
    let Some(hex_digest) = signature_header.trim().strip_prefix("sha256=") else {
        return false;
    };
    let Ok(provided) = hex::decode(hex_digest) else {
        return false;
    };
    let Ok(mut mac) = HmacSha256::new_from_slice(secret.trim().as_bytes()) else {
        return false;
    };
    mac.update(payload);
    mac.verify_slice(&provided).is_ok()
}

/// Money in integer minor units. No floating point and no decimal
/// crate: fiat amounts in this boundary are exact cents/paise.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Money {
    /// Amount in the currency's minor units; may not be negative
    /// for quotes and collections.
    pub amount_minor: i64,
    /// ISO 4217 currency code, upper-case, three letters.
    pub currency: String,
}

/// Why a fiat operation was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FiatError {
    /// Amount was zero or negative where a positive amount is
    /// required, or the currency code was malformed.
    InvalidAmount(String),
    /// Fee exceeded the collection amount.
    FeeExceedsAmount,
    /// Checked arithmetic overflowed.
    Overflow,
    /// No sandbox transaction exists under this id.
    NotFound(String),
}

impl std::fmt::Display for FiatError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidAmount(why) => write!(f, "invalid fiat amount: {why}"),
            Self::FeeExceedsAmount => write!(f, "fiat fee exceeds amount"),
            Self::Overflow => write!(f, "fiat amount arithmetic overflow"),
            Self::NotFound(id) => write!(f, "fiat transaction not found: {id}"),
        }
    }
}

impl std::error::Error for FiatError {}

fn check_money(money: &Money) -> Result<(), FiatError> {
    if money.amount_minor <= 0 {
        return Err(FiatError::InvalidAmount(
            "amount must be positive".to_string(),
        ));
    }
    if money.currency.len() != 3 || !money.currency.bytes().all(|b| b.is_ascii_uppercase()) {
        return Err(FiatError::InvalidAmount(format!(
            "currency must be a three-letter upper-case code: {}",
            money.currency
        )));
    }
    Ok(())
}

/// A sandbox quote. `sandbox` is always `true`: this type is only
/// produced by the test provider below, and the flag travels with
/// the value so a quote can never be silently promoted to a real
/// provider quote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SandboxQuote {
    /// Amount to collect.
    pub amount: Money,
    /// Sandbox fee (2% of the amount, rounded down, minor units).
    pub fee: Money,
    /// Always `true`; present so callers must acknowledge the
    /// quote is simulated.
    pub sandbox: bool,
}

/// Status of a sandbox transaction. There is deliberately no
/// `Completed` variant: sandbox outcomes are simulations, and code
/// that needs a real settlement status cannot obtain one from this
/// module.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SandboxStatus {
    /// Recorded, awaiting a simulated outcome.
    Pending,
    /// Simulated failure, recorded explicitly by a test.
    SimulatedFailure,
}

impl SandboxStatus {
    /// Stable wire name of the status. There is deliberately
    /// no `completed` name: this enum has no such variant.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::SimulatedFailure => "simulated_failure",
        }
    }
}

/// Route state for the fiat HTTP wiring: the sandbox ledger
/// plus the operator's webhook secret, supplied by the caller
/// (startup) from the operator's secret store. The secret is
/// held only here, is never returned by any route, and a
/// missing or unusable secret makes webhook verification
/// fail closed inside [`verify_fiat_webhook`].
#[derive(Debug, Default)]
pub struct FiatRouteState {
    ledger: SandboxLedger,
    webhook_secret: Option<String>,
    sepa_accounts: Vec<crate::sepa_rail::OperatorBankAccount>,
    emvco_registrations: Vec<crate::emvco_rails::EmvcoRegistration>,
    emvco_payments: HashMap<String, EmvcoPaymentRecord>,
    khqr_registrations: Vec<crate::khqr_rail::KhqrRegistration>,
    khqr_payments: HashMap<String, khqr::KhqrPaymentRecord>,
    europe_registrations: Vec<crate::europe_rails::EuropeRegistration>,
    europe_payments: HashMap<String, europe::EuropePaymentRecord>,
    spei_registrations: Vec<crate::spei_rail::SpeiRegistration>,
    spei_payments: HashMap<String, spei::SpeiPaymentRecord>,
    egypt_registrations: Vec<crate::egypt_rail::EgyptRegistration>,
    egypt_payments: HashMap<String, egypt::EgyptPaymentRecord>,
    gulf_registrations: Vec<crate::gulf_rail::GulfRegistration>,
    gulf_payments: HashMap<String, gulf::GulfPaymentRecord>,
    rail_invoice_accounts: HashMap<String, RailInvoiceAccount>,
    fx_store: crate::fx_quotes::FxStore,
}

impl FiatRouteState {
    /// Route state with an empty ledger and the operator's
    /// webhook secret, if one was configured.
    #[must_use]
    pub fn new(webhook_secret: Option<String>) -> Self {
        Self {
            ledger: SandboxLedger::new(),
            webhook_secret,
            sepa_accounts: Vec::new(),
            emvco_registrations: Vec::new(),
            emvco_payments: HashMap::new(),
            khqr_registrations: Vec::new(),
            khqr_payments: HashMap::new(),
            europe_registrations: Vec::new(),
            europe_payments: HashMap::new(),
            spei_registrations: Vec::new(),
            spei_payments: HashMap::new(),
            egypt_registrations: Vec::new(),
            egypt_payments: HashMap::new(),
            gulf_registrations: Vec::new(),
            gulf_payments: HashMap::new(),
            rail_invoice_accounts: HashMap::new(),
            fx_store: crate::fx_quotes::FxStore::new(),
        }
    }

    /// Register a SEPA receiving account at a scope (starts
    /// unverified). Merchant scope is keyed by the merchant's
    /// tenant id from the caller's session claims.
    ///
    /// # Errors
    /// Returns [`crate::sepa_rail::SepaError`] for an invalid
    /// IBAN or holder name.
    pub fn register_sepa_account_scoped(
        &mut self,
        iban: &str,
        holder_name: &str,
        bic: Option<&str>,
        scope: crate::sepa_rail::RailAccountScope,
    ) -> Result<&crate::sepa_rail::OperatorBankAccount, crate::sepa_rail::SepaError> {
        let account =
            crate::sepa_rail::OperatorBankAccount::register_scoped(iban, holder_name, bic, scope)?;
        let index = self.sepa_accounts.len();
        self.sepa_accounts.push(account);
        Ok(&self.sepa_accounts[index])
    }

    /// All registered SEPA accounts, for scope selection.
    #[must_use]
    pub fn sepa_accounts(&self) -> &[crate::sepa_rail::OperatorBankAccount] {
        &self.sepa_accounts
    }

    /// The stored FX rates.
    pub fn fx_store(&mut self) -> &mut crate::fx_quotes::FxStore {
        &mut self.fx_store
    }

    /// Record which rail account an invoice pays. Written when
    /// the rail QR is issued; read back on the invoice record.
    pub fn record_invoice_rail_account(&mut self, invoice_id: &str, record: RailInvoiceAccount) {
        self.rail_invoice_accounts
            .insert(invoice_id.to_string(), record);
    }

    /// The rail account recorded for an invoice, if any.
    #[must_use]
    pub fn invoice_rail_account(&self, invoice_id: &str) -> Option<&RailInvoiceAccount> {
        self.rail_invoice_accounts.get(invoice_id)
    }

    /// Register a SEPA receiving account (starts unverified).
    ///
    /// # Errors
    /// Returns [`crate::sepa_rail::SepaError`] for an invalid
    /// IBAN or holder name.
    pub fn register_sepa_account(
        &mut self,
        iban: &str,
        holder_name: &str,
        bic: Option<&str>,
    ) -> Result<&crate::sepa_rail::OperatorBankAccount, crate::sepa_rail::SepaError> {
        let account = crate::sepa_rail::OperatorBankAccount::register(iban, holder_name, bic)?;
        self.sepa_accounts.push(account);
        match self.sepa_accounts.last() {
            Some(account) => Ok(account),
            None => Err(crate::sepa_rail::SepaError::InvalidIban(
                "registration lost".to_string(),
            )),
        }
    }

    /// A registered SEPA account by IBAN (spaces ignored).
    #[must_use]
    pub fn sepa_account(&self, iban: &str) -> Option<&crate::sepa_rail::OperatorBankAccount> {
        let wanted = iban.replace(' ', "");
        self.sepa_accounts
            .iter()
            .find(|account| account.iban() == wanted)
    }

    /// Register an EMVCo rail identifier at a scope (starts
    /// unverified). Merchant scope is keyed by the merchant's
    /// tenant id from the caller's session claims.
    ///
    /// # Errors
    /// Returns [`crate::emvco_rails::EmvcoError`] for an empty
    /// identifier.
    pub fn register_emvco_scoped(
        &mut self,
        rail: crate::emvco_rails::EmvcoRail,
        account_id: &str,
        scope: crate::sepa_rail::RailAccountScope,
    ) -> Result<&crate::emvco_rails::EmvcoRegistration, crate::emvco_rails::EmvcoError> {
        let registration =
            crate::emvco_rails::EmvcoRegistration::register_scoped(rail, account_id, scope)?;
        let index = self.emvco_registrations.len();
        self.emvco_registrations.push(registration);
        Ok(&self.emvco_registrations[index])
    }

    /// All EMVCo registrations, for scope selection.
    #[must_use]
    pub fn emvco_registrations(&self) -> &[crate::emvco_rails::EmvcoRegistration] {
        &self.emvco_registrations
    }

    /// Register an EMVCo rail identifier (starts unverified).
    ///
    /// # Errors
    /// Returns [`crate::emvco_rails::EmvcoError`] for an empty
    /// identifier.
    pub fn register_emvco(
        &mut self,
        rail: crate::emvco_rails::EmvcoRail,
        account_id: &str,
    ) -> Result<&crate::emvco_rails::EmvcoRegistration, crate::emvco_rails::EmvcoError> {
        self.register_emvco_scoped(
            rail,
            account_id,
            crate::sepa_rail::RailAccountScope::Operator,
        )
    }

    /// A registered EMVCo identifier for one rail at operator
    /// scope.
    #[must_use]
    pub fn emvco_registration(
        &self,
        rail: crate::emvco_rails::EmvcoRail,
    ) -> Option<&crate::emvco_rails::EmvcoRegistration> {
        self.emvco_registrations.iter().find(|registration| {
            registration.rail() == rail
                && registration.scope() == &crate::sepa_rail::RailAccountScope::Operator
        })
    }

    /// Start tracking an EMVCo payment in the `awaiting` state.
    /// The record carries the invoice's merchant id (when the
    /// invoice belongs to a merchant) and the scope of the rail
    /// account the invoice pays, so a later confirmation record
    /// can name merchant + invoice for the operator fee-wallet
    /// deduction.
    #[allow(clippy::too_many_arguments)]
    pub fn start_emvco_payment(
        &mut self,
        invoice_id: &str,
        rail: crate::emvco_rails::EmvcoRail,
        merchant_id: Option<String>,
        account_scope: crate::sepa_rail::RailAccountScope,
        amount_minor: Option<i64>,
        fx_rate_ref: Option<String>,
    ) {
        self.emvco_payments.insert(
            invoice_id.to_string(),
            EmvcoPaymentRecord {
                rail,
                merchant_id,
                account_scope,
                amount_minor,
                currency: rail.currency_alpha(),
                fx_rate_ref,
                state: crate::emvco_rails::RailPaymentState::Awaiting,
            },
        );
    }

    /// The tracked record of an EMVCo payment.
    #[must_use]
    pub fn emvco_payment(&self, invoice_id: &str) -> Option<&EmvcoPaymentRecord> {
        self.emvco_payments.get(invoice_id)
    }

    /// Mutably access a tracked EMVCo payment record.
    pub fn emvco_payment_mut(&mut self, invoice_id: &str) -> Option<&mut EmvcoPaymentRecord> {
        self.emvco_payments.get_mut(invoice_id)
    }

    /// Record the operator's attestation for a SEPA account.
    pub fn verify_sepa_account(&mut self, iban: &str) -> bool {
        let wanted = iban.replace(' ', "");
        match self
            .sepa_accounts
            .iter_mut()
            .find(|account| account.iban() == wanted)
        {
            Some(account) => {
                account.mark_verified_by_operator();
                true
            }
            None => false,
        }
    }

    /// The sandbox ledger.
    pub fn ledger(&mut self) -> &mut SandboxLedger {
        &mut self.ledger
    }

    /// Whether a webhook secret was configured at all. An
    /// absent secret is reported as 503 by the webhook route;
    /// a present but unusable secret fails verification.
    #[must_use]
    pub fn webhook_configured(&self) -> bool {
        self.webhook_secret.is_some()
    }

    /// Verify a provider webhook against the configured
    /// secret. Returns `false` when no secret is configured.
    #[must_use]
    pub fn check_webhook_signature(&self, payload: &[u8], signature_header: &str) -> bool {
        match &self.webhook_secret {
            Some(secret) => verify_fiat_webhook(secret, payload, signature_header),
            None => false,
        }
    }
}

/// One tracked EMVCo payment: its rail, the merchant the
/// invoice belongs to (if any), the scope of the rail account
/// chosen for the invoice, and its confirmation state. The
/// account owner confirms: the operator for an operator-scope
/// account, the merchant himself for a merchant-scope account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmvcoPaymentRecord {
    /// Which rail the payment is on.
    pub rail: crate::emvco_rails::EmvcoRail,
    /// The merchant the invoice belongs to, when it has one.
    /// Carried so the confirmation record can name merchant +
    /// invoice for the operator fee-wallet deduction.
    pub merchant_id: Option<String>,
    /// The scope of the rail account chosen for this invoice
    /// (merchant's own if registered, otherwise operator's).
    pub account_scope: crate::sepa_rail::RailAccountScope,
    /// Fiat amount in minor units, when the payload carried
    /// one. Carried into the confirmation record for the
    /// operator fee pull.
    pub amount_minor: Option<i64>,
    /// ISO 4217 alphabetic currency of the payment.
    pub currency: &'static str,
    /// Reference to the stored FX rate for this invoice, when
    /// one was stored. The fiat fee is pulled at this stored
    /// rate, never at a live rate.
    pub fx_rate_ref: Option<String>,
    /// The confirmation state machine.
    pub state: crate::emvco_rails::RailPaymentState,
}

/// Which rail account an invoice pays, recorded when its
/// rail QR is issued: the rail, the account's scope, the
/// account identifier, and the merchant the invoice belongs
/// to (when any). A merchant-scope invoice pays the
/// merchant's own bank account directly.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RailInvoiceAccount {
    /// Rail wire name (`sepa`, `upi`, or an EMVCo rail name).
    pub rail: String,
    /// The chosen account's scope.
    pub scope: crate::sepa_rail::RailAccountScope,
    /// The chosen account identifier (IBAN or rail identity).
    pub account_id: String,
    /// The merchant the invoice belongs to, when any.
    pub merchant_id: Option<String>,
}

/// One recorded sandbox transaction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SandboxTransaction {
    /// Caller-supplied id (the sandbox generates none, so tests
    /// stay deterministic).
    pub id: String,
    /// Amount recorded at initiation.
    pub amount: Money,
    /// Current simulated status.
    pub status: SandboxStatus,
}

/// In-memory sandbox ledger for UPI-style collections.
///
/// Test-only: it moves no money, calls no provider and persists
/// nothing. It exists so integration code can be exercised against
/// honest semantics — recorded data or `NotFound`, never invented
/// results.
#[derive(Debug, Default)]
pub struct SandboxLedger {
    transactions: HashMap<String, SandboxTransaction>,
}

impl SandboxLedger {
    /// An empty ledger.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Quote a collection at the sandbox 2% fee.
    ///
    /// # Errors
    /// Returns [`FiatError`] for a non-positive amount, a malformed
    /// currency or arithmetic overflow.
    pub fn quote(&self, amount: &Money) -> Result<SandboxQuote, FiatError> {
        check_money(amount)?;
        let fee_minor = amount
            .amount_minor
            .checked_mul(2)
            .ok_or(FiatError::Overflow)?
            / 100;
        Ok(SandboxQuote {
            amount: amount.clone(),
            fee: Money {
                amount_minor: fee_minor,
                currency: amount.currency.clone(),
            },
            sandbox: true,
        })
    }

    /// Record a new collection as [`SandboxStatus::Pending`] and
    /// return it. The fee from [`SandboxLedger::quote`] must not
    /// exceed the amount.
    ///
    /// # Errors
    /// Returns [`FiatError`] for invalid money or a fee above the
    /// amount.
    pub fn initiate_collection(
        &mut self,
        id: &str,
        amount: &Money,
        fee: &Money,
    ) -> Result<SandboxTransaction, FiatError> {
        check_money(amount)?;
        if fee.amount_minor < 0 || fee.currency != amount.currency {
            return Err(FiatError::InvalidAmount(
                "fee currency must match amount currency".to_string(),
            ));
        }
        if fee.amount_minor > amount.amount_minor {
            return Err(FiatError::FeeExceedsAmount);
        }
        let transaction = SandboxTransaction {
            id: id.to_string(),
            amount: amount.clone(),
            status: SandboxStatus::Pending,
        };
        self.transactions
            .insert(id.to_string(), transaction.clone());
        Ok(transaction)
    }

    /// Look up a recorded transaction. Unknown ids are an error,
    /// never a fabricated success.
    ///
    /// # Errors
    /// Returns [`FiatError::NotFound`] for an unknown id.
    pub fn status(&self, id: &str) -> Result<SandboxTransaction, FiatError> {
        self.transactions
            .get(id)
            .cloned()
            .ok_or_else(|| FiatError::NotFound(id.to_string()))
    }

    /// Record a simulated failure for a known transaction (the
    /// only terminal sandbox outcome).
    ///
    /// # Errors
    /// Returns [`FiatError::NotFound`] for an unknown id.
    pub fn record_simulated_failure(&mut self, id: &str) -> Result<(), FiatError> {
        let transaction = self
            .transactions
            .get_mut(id)
            .ok_or_else(|| FiatError::NotFound(id.to_string()))?;
        transaction.status = SandboxStatus::SimulatedFailure;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECRET: &str = "fiat-webhook-secret-0123456789";

    fn sign(secret: &str, payload: &[u8]) -> String {
        let mut mac = HmacSha256::new_from_slice(secret.as_bytes()).expect("hmac key");
        mac.update(payload);
        format!("sha256={}", hex::encode(mac.finalize().into_bytes()))
    }

    fn inr(amount_minor: i64) -> Money {
        Money {
            amount_minor,
            currency: "INR".to_string(),
        }
    }

    #[test]
    fn fiat_webhook_valid_hmac_accepted() {
        let payload = br#"{"transaction_id":"t1","status":"pending"}"#;
        assert!(verify_fiat_webhook(SECRET, payload, &sign(SECRET, payload)));
    }

    #[test]
    fn fiat_webhook_tampered_payload_and_wrong_secret_rejected() {
        let payload = br#"{"transaction_id":"t1","status":"pending"}"#;
        let header = sign(SECRET, payload);
        assert!(!verify_fiat_webhook(
            SECRET,
            br#"{"transaction_id":"t1","status":"completed"}"#,
            &header
        ));
        assert!(!verify_fiat_webhook(
            "another-webhook-secret-abcdef",
            payload,
            &header
        ));
    }

    #[test]
    fn fiat_webhook_secret_as_signature_rejected() {
        // Regression: the old mock accepted the secret itself as
        // the signature. That must never verify again.
        let payload = b"any payload";
        assert!(!verify_fiat_webhook(SECRET, payload, SECRET));
        assert!(!verify_fiat_webhook(
            SECRET,
            payload,
            &format!("sha256={SECRET}")
        ));
        assert!(!verify_fiat_webhook(SECRET, payload, "sha256=not-hex"));
        assert!(!verify_fiat_webhook(SECRET, payload, ""));
    }

    #[test]
    fn fiat_webhook_placeholder_secrets_fail_closed() {
        let payload = b"payload";
        for weak in [
            "",
            "short",
            "test-secret",
            "TEST_SECRET",
            "changeme",
            "secret",
        ] {
            assert!(
                !verify_fiat_webhook(weak, payload, &sign(weak, payload)),
                "placeholder secret must fail closed: {weak:?}"
            );
        }
    }

    #[test]
    fn fiat_sandbox_quote_fee_math_and_flag() {
        let ledger = SandboxLedger::new();
        let quote = ledger.quote(&inr(10_000)).expect("quote");
        assert_eq!(quote.fee.amount_minor, 200);
        assert!(quote.sandbox);
        assert!(ledger.quote(&inr(0)).is_err());
        assert!(ledger
            .quote(&Money {
                amount_minor: 100,
                currency: "inr".to_string(),
            })
            .is_err());
    }

    #[test]
    fn fiat_sandbox_status_is_recorded_or_not_found_never_invented() {
        let mut ledger = SandboxLedger::new();
        // Unknown id: the old UPI stub returned a fabricated
        // Completed with invented amounts here.
        assert_eq!(
            ledger.status("missing"),
            Err(FiatError::NotFound("missing".to_string()))
        );
        let amount = inr(5_000);
        let fee = Money {
            amount_minor: 100,
            currency: "INR".to_string(),
        };
        let recorded = ledger
            .initiate_collection("txn-1", &amount, &fee)
            .expect("initiate");
        assert_eq!(recorded.status, SandboxStatus::Pending);
        assert_eq!(ledger.status("txn-1").expect("recorded").amount, amount);
        ledger.record_simulated_failure("txn-1").expect("record");
        assert_eq!(
            ledger.status("txn-1").expect("recorded").status,
            SandboxStatus::SimulatedFailure
        );
        assert!(ledger.record_simulated_failure("missing").is_err());
    }

    #[test]
    fn fiat_sandbox_fee_above_amount_rejected() {
        let mut ledger = SandboxLedger::new();
        let fee = Money {
            amount_minor: 600,
            currency: "INR".to_string(),
        };
        assert_eq!(
            ledger.initiate_collection("txn-2", &inr(500), &fee),
            Err(FiatError::FeeExceedsAmount)
        );
    }
}
