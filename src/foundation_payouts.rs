//! Foundation payouts: testnet-only payout lifecycle with
//! maker-checker approval and a real one-time code
//! (feature `payouts`, off by default: no payout types, no
//! routes and no behaviour change in a default or minimal
//! build).
//!
//! Scope, stated plainly: this packet is the payout record
//! and its rules, held in memory by the API layer. The schema
//! for a later database-backed store is in
//! `migrations/0016_foundation_payouts.sql`. There is no chain
//! submission in this packet: [`PayoutBook::submit`] always
//! refuses with [`PayoutError::NotSubmitted`] and never
//! invents a transaction hash, because this node has no
//! payout signer wired. A payout can only reach
//! [`PayoutStatus::Submitted`] if a future packet wires a
//! real chain submitter that returns a real hash.
//!
//! Rules enforced here, each with a test:
//! - Testnet chains only: Base Sepolia (84532) and BSC
//!   Testnet (97). Every other chain id, mainnet ids such
//!   as 1, 56 and 8453 included, is refused before any
//!   record is created.
//! - Maker-checker: the maker of a payout can never approve
//!   it; a different approver is required.
//! - One-time code: approval needs a code that was issued
//!   for that payout. Only the SHA-256 hash of the code is
//!   stored, the code expires, a successful use burns it,
//!   and the hash comparison is constant-time (`subtle`).
//!   A wrong code is refused and changes nothing.
//! - Tenant and project isolation: every operation takes a
//!   [`PayoutActor`] and checks the payout's tenant and
//!   project against the actor BEFORE any mutation. A
//!   cross-tenant or cross-project call is refused and the
//!   stored payout is left exactly as it was.
//! - Input validation uses `garde` (the same library as the
//!   `validation` feature): positive integer amount, EVM
//!   address shapes, bounded symbol and idempotency key.
//!
//! Authorization itself (who may act for a project) is not
//! decided here: the API layer gates every endpoint with
//! the Casbin enforcer in `crate::rbac` (resource `payout`)
//! before it calls this book, and this book re-checks
//! tenant, project and maker as a second line.

use std::fmt;

use garde::Validate;
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use uuid::Uuid;

/// Chain ids this packet will ever pay out on: testnets only.
pub const TESTNET_CHAIN_IDS: [i64; 2] = [84532, 97];

/// Lifetime of an issued one-time code, in seconds.
pub const OTP_TTL_SECS: i64 = 600;

/// Whether a chain id is an allowed testnet.
#[must_use]
pub fn is_testnet_chain(chain_id: i64) -> bool {
    TESTNET_CHAIN_IDS.contains(&chain_id)
}

/// Who is acting on the book: the authenticated caller's
/// user, tenant and project, as gated by Casbin in the API
/// layer. The book trusts none of the payout's own fields;
/// it compares them against this actor on every call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PayoutActor {
    pub user: Uuid,
    pub tenant: Uuid,
    pub project: Uuid,
}

/// Payout lifecycle. `Submitted` exists for the future real
/// chain submitter; nothing in this packet sets it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PayoutStatus {
    Draft,
    Approved,
    // Never set in this packet: only a future real chain
    // submitter may set it, with a real hash.
    #[allow(dead_code)]
    Submitted,
}

impl PayoutStatus {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::Approved => "approved",
            Self::Submitted => "submitted",
        }
    }
}

impl fmt::Display for PayoutStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Create-payout input, validated by `garde` before any
/// record exists. Amount is an integer string in minor
/// units: the pattern refuses zero, negatives, decimals
/// and empty text.
#[derive(Debug, Clone, PartialEq, Eq, Validate)]
pub struct CreatePayoutInput {
    #[garde(range(min = 1))]
    pub chain_id: i64,
    #[garde(pattern("^0x[0-9a-fA-F]{40}$"))]
    pub token_address: String,
    #[garde(length(min = 1, max = 10))]
    pub token_symbol: String,
    #[garde(range(min = 0, max = 36))]
    pub token_decimals: i64,
    #[garde(pattern("^[1-9][0-9]*$"))]
    pub amount: String,
    #[garde(pattern("^0x[0-9a-fA-F]{40}$"))]
    pub recipient_address: String,
    #[garde(length(min = 1, max = 128))]
    pub idempotency_key: String,
}

impl CreatePayoutInput {
    fn try_validate(&self) -> Result<(), PayoutError> {
        Validate::validate(self).map_err(|report| PayoutError::Validation(report.to_string()))
    }
}

/// A stored one-time code challenge. Only the SHA-256 hash
/// of the code is kept; the plaintext code exists only in
/// the [`IssuedOtp`] handed back once at issue time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OtpChallenge {
    code_hash_hex: String,
    expires_at_unix: i64,
    used: bool,
}

/// The plaintext one-time code, returned once when issued
/// so the caller can deliver it to the approver out of
/// band. It is never stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IssuedOtp {
    pub code: String,
    pub expires_at_unix: i64,
}

fn code_for(payout_id: Uuid, entropy: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(payout_id.as_bytes());
    hasher.update(entropy);
    let digest = hasher.finalize();
    let seed = u32::from_be_bytes([digest[0], digest[1], digest[2], digest[3]]);
    format!("{:06}", seed % 1_000_000)
}

fn hash_code(code: &str) -> String {
    hex::encode(Sha256::digest(code.as_bytes()))
}

impl OtpChallenge {
    /// Issue a fresh challenge for a payout. `entropy` is
    /// supplied by the caller (the API layer passes fresh
    /// random bytes); the derived code is returned once and
    /// only its hash is stored.
    #[must_use]
    pub fn issue(payout_id: Uuid, entropy: &[u8], now_unix: i64) -> (Self, IssuedOtp) {
        let code = code_for(payout_id, entropy);
        let expires_at_unix = now_unix.saturating_add(OTP_TTL_SECS);
        (
            Self {
                code_hash_hex: hash_code(&code),
                expires_at_unix,
                used: false,
            },
            IssuedOtp {
                code,
                expires_at_unix,
            },
        )
    }

    /// Verify a presented code. Constant-time hash
    /// comparison; a wrong code is refused and does NOT
    /// burn the challenge, an expired or already-used code
    /// is refused, and a correct code burns the challenge
    /// so it can never be replayed.
    pub fn verify(&mut self, presented: &str, now_unix: i64) -> Result<(), PayoutError> {
        if self.used {
            return Err(PayoutError::OtpAlreadyUsed);
        }
        if now_unix > self.expires_at_unix {
            return Err(PayoutError::OtpExpired);
        }
        let candidate = hash_code(presented);
        if !bool::from(candidate.as_bytes().ct_eq(self.code_hash_hex.as_bytes())) {
            return Err(PayoutError::InvalidOtp);
        }
        self.used = true;
        Ok(())
    }
}

/// One payout record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Payout {
    id: Uuid,
    tenant_id: Uuid,
    project_id: Uuid,
    chain_id: i64,
    token_address: String,
    token_symbol: String,
    token_decimals: i64,
    amount: String,
    recipient_address: String,
    maker_user_id: Uuid,
    approver_user_id: Option<Uuid>,
    status: PayoutStatus,
    idempotency_key: String,
    otp: Option<OtpChallenge>,
    tx_hash: Option<String>,
    created_at_unix: i64,
    approved_at_unix: Option<i64>,
}

impl Payout {
    #[must_use]
    pub const fn id(&self) -> Uuid {
        self.id
    }
    #[must_use]
    pub const fn tenant_id(&self) -> Uuid {
        self.tenant_id
    }
    #[must_use]
    pub const fn project_id(&self) -> Uuid {
        self.project_id
    }
    #[must_use]
    pub const fn chain_id(&self) -> i64 {
        self.chain_id
    }
    #[must_use]
    pub fn token_address(&self) -> &str {
        &self.token_address
    }
    #[must_use]
    pub fn token_symbol(&self) -> &str {
        &self.token_symbol
    }
    #[must_use]
    pub const fn token_decimals(&self) -> i64 {
        self.token_decimals
    }
    #[must_use]
    pub fn amount(&self) -> &str {
        &self.amount
    }
    #[must_use]
    pub fn recipient_address(&self) -> &str {
        &self.recipient_address
    }
    #[must_use]
    pub const fn maker_user_id(&self) -> Uuid {
        self.maker_user_id
    }
    #[must_use]
    pub const fn approver_user_id(&self) -> Option<Uuid> {
        self.approver_user_id
    }
    #[must_use]
    pub const fn status(&self) -> PayoutStatus {
        self.status
    }
    #[must_use]
    pub fn idempotency_key(&self) -> &str {
        &self.idempotency_key
    }
    #[must_use]
    pub fn tx_hash(&self) -> Option<&str> {
        self.tx_hash.as_deref()
    }
    #[must_use]
    pub const fn created_at_unix(&self) -> i64 {
        self.created_at_unix
    }
    #[must_use]
    pub const fn approved_at_unix(&self) -> Option<i64> {
        self.approved_at_unix
    }
}

/// In-memory payout book. Every mutating method checks
/// the actor's tenant and project against the stored
/// payout BEFORE it changes anything, so a refused call
/// leaves the book byte-for-byte unchanged.
#[derive(Debug, Default)]
pub struct PayoutBook {
    payouts: Vec<Payout>,
}

impl PayoutBook {
    #[must_use]
    pub fn new() -> Self {
        Self {
            payouts: Vec::new(),
        }
    }

    fn find(&self, payout_id: Uuid) -> Result<usize, PayoutError> {
        self.payouts
            .iter()
            .position(|payout| payout.id == payout_id)
            .ok_or(PayoutError::NotFound)
    }

    /// The isolation check, always before any mutation:
    /// the payout must belong to the actor's tenant AND
    /// project.
    fn check_scope(actor: &PayoutActor, payout: &Payout) -> Result<(), PayoutError> {
        if payout.tenant_id != actor.tenant || payout.project_id != actor.project {
            return Err(PayoutError::CrossTenant);
        }
        Ok(())
    }

    /// Create a draft payout for the actor's own tenant
    /// and project. Validation and the testnet check run
    /// before the record is pushed, so a refused create
    /// adds nothing.
    pub fn create(
        &mut self,
        actor: &PayoutActor,
        input: &CreatePayoutInput,
        payout_id: Uuid,
        now_unix: i64,
    ) -> Result<Payout, PayoutError> {
        input.try_validate()?;
        if !is_testnet_chain(input.chain_id) {
            return Err(PayoutError::ChainNotTestnet {
                chain_id: input.chain_id,
            });
        }
        if self.payouts.iter().any(|payout| {
            payout.tenant_id == actor.tenant && payout.idempotency_key == input.idempotency_key
        }) {
            return Err(PayoutError::IdempotencyConflict);
        }
        let payout = Payout {
            id: payout_id,
            tenant_id: actor.tenant,
            project_id: actor.project,
            chain_id: input.chain_id,
            token_address: input.token_address.clone(),
            token_symbol: input.token_symbol.clone(),
            token_decimals: input.token_decimals,
            amount: input.amount.clone(),
            recipient_address: input.recipient_address.clone(),
            maker_user_id: actor.user,
            approver_user_id: None,
            status: PayoutStatus::Draft,
            idempotency_key: input.idempotency_key.clone(),
            otp: None,
            tx_hash: None,
            created_at_unix: now_unix,
            approved_at_unix: None,
        };
        self.payouts.push(payout.clone());
        Ok(payout)
    }

    /// Read one payout, scoped to the actor.
    pub fn get(&self, actor: &PayoutActor, payout_id: Uuid) -> Result<Payout, PayoutError> {
        let payout = &self.payouts[self.find(payout_id)?];
        Self::check_scope(actor, payout)?;
        Ok(payout.clone())
    }

    /// List the actor's own tenant/project payouts only.
    #[must_use]
    pub fn list(&self, actor: &PayoutActor) -> Vec<Payout> {
        self.payouts
            .iter()
            .filter(|payout| payout.tenant_id == actor.tenant && payout.project_id == actor.project)
            .cloned()
            .collect()
    }

    /// Issue (or re-issue) the approval one-time code for
    /// a draft payout. Scope is checked before the
    /// challenge is stored.
    pub fn issue_otp(
        &mut self,
        actor: &PayoutActor,
        payout_id: Uuid,
        entropy: &[u8],
        now_unix: i64,
    ) -> Result<IssuedOtp, PayoutError> {
        let index = self.find(payout_id)?;
        Self::check_scope(actor, &self.payouts[index])?;
        if self.payouts[index].status != PayoutStatus::Draft {
            return Err(PayoutError::InvalidTransition);
        }
        let (challenge, issued) = OtpChallenge::issue(payout_id, entropy, now_unix);
        self.payouts[index].otp = Some(challenge);
        Ok(issued)
    }

    /// Approve a draft payout. Order is load-bearing:
    /// scope first, then maker-checker, then state, then
    /// the one-time code; the record is mutated only after
    /// every check has passed, so any refusal leaves the
    /// payout in `Draft` with no approver recorded.
    pub fn approve(
        &mut self,
        actor: &PayoutActor,
        payout_id: Uuid,
        otp_code: &str,
        now_unix: i64,
    ) -> Result<Payout, PayoutError> {
        let index = self.find(payout_id)?;
        Self::check_scope(actor, &self.payouts[index])?;
        if self.payouts[index].maker_user_id == actor.user {
            return Err(PayoutError::SelfApproval);
        }
        if self.payouts[index].status != PayoutStatus::Draft {
            return Err(PayoutError::InvalidTransition);
        }
        let Some(challenge) = self.payouts[index].otp.as_mut() else {
            return Err(PayoutError::OtpRequired);
        };
        challenge.verify(otp_code, now_unix)?;
        let payout = &mut self.payouts[index];
        payout.approver_user_id = Some(actor.user);
        payout.status = PayoutStatus::Approved;
        payout.approved_at_unix = Some(now_unix);
        Ok(payout.clone())
    }

    /// Submit an approved payout. This packet wires no
    /// chain submitter, so submission is always refused
    /// honestly: the payout stays `Approved` and its
    /// transaction hash stays `None`. Inventing a hash
    /// here would be a false submission record.
    pub fn submit(&mut self, actor: &PayoutActor, payout_id: Uuid) -> Result<Payout, PayoutError> {
        let index = self.find(payout_id)?;
        Self::check_scope(actor, &self.payouts[index])?;
        if self.payouts[index].status != PayoutStatus::Approved {
            return Err(PayoutError::InvalidTransition);
        }
        Err(PayoutError::NotSubmitted)
    }
}

/// Why a payout operation was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PayoutError {
    Validation(String),
    ChainNotTestnet { chain_id: i64 },
    IdempotencyConflict,
    NotFound,
    CrossTenant,
    SelfApproval,
    InvalidTransition,
    OtpRequired,
    OtpAlreadyUsed,
    OtpExpired,
    InvalidOtp,
    NotSubmitted,
}

impl fmt::Display for PayoutError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Validation(report) => write!(f, "invalid payout input: {report}"),
            Self::ChainNotTestnet { chain_id } => {
                write!(f, "chain {chain_id} refused: testnet chains only")
            }
            Self::IdempotencyConflict => f.write_str("idempotency key already used"),
            Self::NotFound => f.write_str("payout not found"),
            Self::CrossTenant => f.write_str("payout belongs to another tenant or project"),
            Self::SelfApproval => f.write_str("maker cannot approve their own payout"),
            Self::InvalidTransition => f.write_str("payout is not in the required state"),
            Self::OtpRequired => f.write_str("no one-time code has been issued"),
            Self::OtpAlreadyUsed => f.write_str("one-time code already used"),
            Self::OtpExpired => f.write_str("one-time code expired"),
            Self::InvalidOtp => f.write_str("invalid one-time code"),
            Self::NotSubmitted => {
                f.write_str("not submitted: no chain submitter is wired in this packet")
            }
        }
    }
}

impl std::error::Error for PayoutError {}

#[cfg(test)]
mod tests;
