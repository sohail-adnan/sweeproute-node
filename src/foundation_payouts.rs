//! Foundation payouts: testnet-only payout lifecycle with
//! maker-checker approval and a real one-time code
//! (feature `payouts`, off by default: no payout types, no
//! routes and no behaviour change in a default or minimal
//! build).
//!
//! Scope, stated plainly: this file is the payout record
//! and its rules. The records themselves live in the
//! database: `crate::db` (`src/db/payouts.rs`) stores them
//! in the `foundation_payouts` table created by
//! `migrations/0016_foundation_payouts.sql`, behind the
//! same API as before. Nothing is held in memory by the
//! API layer any more. There is no chain submission in
//! this packet: [`Payout::submit`] always refuses with
//! [`PayoutError::NotSubmitted`] and never invents a
//! transaction hash, because this node has no payout
//! signer wired. A submitted state can only be added by a
//! future packet that wires a real chain submitter
//! returning a real hash.
//!
//! The two schema mismatches the in-memory record used to
//! have are resolved here:
//! - `recipient_checksum` is a real field, populated at
//!   create time with the EIP-55 checksum of the recipient
//!   address (the same checksum the `foundation_recipients`
//!   table stores in its `checksum` column).
//! - Times are proper timestamps (`time::OffsetDateTime`,
//!   matching the migration's `TIMESTAMPTZ` columns), not
//!   integer seconds.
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
//!   stored, the code expires, a successful use burns it
//!   (its use time is recorded), and the hash comparison is
//!   constant-time (`subtle`). A wrong code is refused and
//!   changes nothing.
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
//! before it touches the store, and the store re-checks
//! tenant, project and maker as a second line.

use std::fmt;

use garde::Validate;
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use sweeproute_core::evm::{format_eip55, parse_address};
use time::{Duration, OffsetDateTime};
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

/// The EIP-55 checksum of an EVM address, as stored in
/// `foundation_payouts.recipient_checksum` (and in
/// `foundation_recipients.checksum`). A malformed address
/// is a validation error, never a panic.
pub fn recipient_checksum(address: &str) -> Result<String, PayoutError> {
    let parsed = parse_address(address)
        .map_err(|error| PayoutError::Validation(format!("recipient address: {error}")))?;
    Ok(format_eip55(&parsed))
}

/// Who is acting on the store: the authenticated caller's
/// user, tenant and project, as gated by Casbin in the API
/// layer. The store trusts none of the payout's own fields;
/// it compares them against this actor on every call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PayoutActor {
    pub user: Uuid,
    pub tenant: Uuid,
    pub project: Uuid,
}

/// Payout lifecycle in this packet. A submitted state is
/// deliberately absent: only a future real chain submitter
/// may add it, together with a real transaction hash. The
/// database column also allows later states; a row in one
/// of those states cannot be loaded by this packet and the
/// store reports it as a store error instead of guessing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PayoutStatus {
    Draft,
    Approved,
}

impl PayoutStatus {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::Approved => "approved",
        }
    }

    /// Parse the stored status text. Unknown values return
    /// `None` so the caller fails closed.
    #[must_use]
    pub fn parse(stored: &str) -> Option<Self> {
        match stored {
            "draft" => Some(Self::Draft),
            "approved" => Some(Self::Approved),
            _ => None,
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
/// the [`IssuedOtp`] handed back once at issue time. The
/// expiry and the use time are proper timestamps, matching
/// the `otp_expires_at` and `otp_used_at` columns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OtpChallenge {
    code_hash_hex: String,
    expires_at: OffsetDateTime,
    used_at: Option<OffsetDateTime>,
}

/// The plaintext one-time code, returned once when issued
/// so the caller can deliver it to the approver out of
/// band. It is never stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IssuedOtp {
    pub code: String,
    pub expires_at: OffsetDateTime,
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
    pub fn issue(payout_id: Uuid, entropy: &[u8], now: OffsetDateTime) -> (Self, IssuedOtp) {
        let code = code_for(payout_id, entropy);
        let expires_at = now + Duration::seconds(OTP_TTL_SECS);
        (
            Self {
                code_hash_hex: hash_code(&code),
                expires_at,
                used_at: None,
            },
            IssuedOtp { code, expires_at },
        )
    }

    /// Rebuild a challenge from its stored columns.
    #[must_use]
    pub(crate) const fn from_store(
        code_hash_hex: String,
        expires_at: OffsetDateTime,
        used_at: Option<OffsetDateTime>,
    ) -> Self {
        Self {
            code_hash_hex,
            expires_at,
            used_at,
        }
    }

    #[must_use]
    pub fn code_hash_hex(&self) -> &str {
        &self.code_hash_hex
    }

    #[must_use]
    pub const fn expires_at(&self) -> OffsetDateTime {
        self.expires_at
    }

    #[must_use]
    pub const fn used_at(&self) -> Option<OffsetDateTime> {
        self.used_at
    }

    #[must_use]
    pub const fn is_used(&self) -> bool {
        self.used_at.is_some()
    }

    /// Verify a presented code. Constant-time hash
    /// comparison; a wrong code is refused and does NOT
    /// burn the challenge, an expired or already-used code
    /// is refused, and a correct code burns the challenge
    /// (recording the use time) so it can never be replayed.
    pub fn verify(&mut self, presented: &str, now: OffsetDateTime) -> Result<(), PayoutError> {
        if self.is_used() {
            return Err(PayoutError::OtpAlreadyUsed);
        }
        if now > self.expires_at {
            return Err(PayoutError::OtpExpired);
        }
        let candidate = hash_code(presented);
        if !bool::from(candidate.as_bytes().ct_eq(self.code_hash_hex.as_bytes())) {
            return Err(PayoutError::InvalidOtp);
        }
        self.used_at = Some(now);
        Ok(())
    }
}

/// One payout record, mirroring one `foundation_payouts`
/// row column for column (see the store in
/// `src/db/payouts.rs`).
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
    recipient_checksum: String,
    maker_user_id: Uuid,
    approver_user_id: Option<Uuid>,
    status: PayoutStatus,
    idempotency_key: String,
    otp: Option<OtpChallenge>,
    tx_hash: Option<String>,
    created_at: OffsetDateTime,
    approved_at: Option<OffsetDateTime>,
    updated_at: OffsetDateTime,
}

impl Payout {
    /// Build a new draft payout for the actor's own tenant
    /// and project. Validation, the testnet check and the
    /// recipient checksum all run here, before the store
    /// inserts anything, so a refused create adds no row.
    pub fn new_draft(
        actor: &PayoutActor,
        input: &CreatePayoutInput,
        payout_id: Uuid,
        now: OffsetDateTime,
    ) -> Result<Self, PayoutError> {
        input.try_validate()?;
        if !is_testnet_chain(input.chain_id) {
            return Err(PayoutError::ChainNotTestnet {
                chain_id: input.chain_id,
            });
        }
        Ok(Self {
            id: payout_id,
            tenant_id: actor.tenant,
            project_id: actor.project,
            chain_id: input.chain_id,
            token_address: input.token_address.clone(),
            token_symbol: input.token_symbol.clone(),
            token_decimals: input.token_decimals,
            amount: input.amount.clone(),
            recipient_address: input.recipient_address.clone(),
            recipient_checksum: recipient_checksum(&input.recipient_address)?,
            maker_user_id: actor.user,
            approver_user_id: None,
            status: PayoutStatus::Draft,
            idempotency_key: input.idempotency_key.clone(),
            otp: None,
            tx_hash: None,
            created_at: now,
            approved_at: None,
            updated_at: now,
        })
    }

    /// Rebuild a record from its stored row. Only the
    /// database store calls this; every field comes from
    /// the row, nothing is defaulted or invented.
    #[allow(clippy::too_many_arguments)]
    #[must_use]
    pub(crate) const fn from_store(
        id: Uuid,
        status: PayoutStatus,
        tenant_id: Uuid,
        created_at: OffsetDateTime,
        project_id: Uuid,
        chain_id: i64,
        updated_at: OffsetDateTime,
        token_address: String,
        amount: String,
        token_symbol: String,
        approved_at: Option<OffsetDateTime>,
        token_decimals: i64,
        recipient_address: String,
        approver_user_id: Option<Uuid>,
        recipient_checksum: String,
        maker_user_id: Uuid,
        idempotency_key: String,
        tx_hash: Option<String>,
        otp: Option<OtpChallenge>,
    ) -> Self {
        Self {
            id,
            tenant_id,
            project_id,
            chain_id,
            token_address,
            token_symbol,
            token_decimals,
            amount,
            recipient_address,
            recipient_checksum,
            maker_user_id,
            approver_user_id,
            status,
            idempotency_key,
            otp,
            tx_hash,
            created_at,
            approved_at,
            updated_at,
        }
    }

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
    /// The EIP-55 checksum of the recipient address, stored
    /// in the row's `recipient_checksum` column.
    #[must_use]
    pub fn recipient_checksum(&self) -> &str {
        &self.recipient_checksum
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
    pub const fn otp(&self) -> Option<&OtpChallenge> {
        self.otp.as_ref()
    }
    #[must_use]
    pub fn tx_hash(&self) -> Option<&str> {
        self.tx_hash.as_deref()
    }
    #[must_use]
    pub const fn created_at(&self) -> OffsetDateTime {
        self.created_at
    }
    #[must_use]
    pub const fn approved_at(&self) -> Option<OffsetDateTime> {
        self.approved_at
    }
    #[must_use]
    pub const fn updated_at(&self) -> OffsetDateTime {
        self.updated_at
    }

    /// The isolation check, always before any mutation:
    /// the payout must belong to the actor's tenant AND
    /// project.
    pub fn check_scope(&self, actor: &PayoutActor) -> Result<(), PayoutError> {
        if self.tenant_id != actor.tenant || self.project_id != actor.project {
            return Err(PayoutError::CrossTenant);
        }
        Ok(())
    }

    /// Issue (or re-issue) the approval one-time code for a
    /// draft payout. Scope is checked before the challenge
    /// is stored. The caller (the database store) persists
    /// the new challenge after this returns.
    pub fn issue_otp(
        &mut self,
        actor: &PayoutActor,
        entropy: &[u8],
        now: OffsetDateTime,
    ) -> Result<IssuedOtp, PayoutError> {
        self.check_scope(actor)?;
        if self.status != PayoutStatus::Draft {
            return Err(PayoutError::InvalidTransition);
        }
        let (challenge, issued) = OtpChallenge::issue(self.id, entropy, now);
        self.otp = Some(challenge);
        self.updated_at = now;
        Ok(issued)
    }

    /// Approve a draft payout. Order is load-bearing:
    /// scope first, then maker-checker, then state, then
    /// the one-time code; the record is mutated only after
    /// every check has passed, so any refusal leaves the
    /// payout in `Draft` with no approver recorded. The
    /// caller persists the change after this returns.
    pub fn approve(
        &mut self,
        actor: &PayoutActor,
        otp_code: &str,
        now: OffsetDateTime,
    ) -> Result<(), PayoutError> {
        self.check_scope(actor)?;
        if self.maker_user_id == actor.user {
            return Err(PayoutError::SelfApproval);
        }
        if self.status != PayoutStatus::Draft {
            return Err(PayoutError::InvalidTransition);
        }
        let Some(challenge) = self.otp.as_mut() else {
            return Err(PayoutError::OtpRequired);
        };
        challenge.verify(otp_code, now)?;
        self.approver_user_id = Some(actor.user);
        self.status = PayoutStatus::Approved;
        self.approved_at = Some(now);
        self.updated_at = now;
        Ok(())
    }

    /// Submit an approved payout. This packet wires no
    /// chain submitter, so submission is always refused
    /// honestly: the payout stays `Approved` and its
    /// transaction hash stays `None`. Inventing a hash
    /// here would be a false submission record.
    pub fn submit(&self, actor: &PayoutActor) -> Result<(), PayoutError> {
        self.check_scope(actor)?;
        if self.status != PayoutStatus::Approved {
            return Err(PayoutError::InvalidTransition);
        }
        Err(PayoutError::NotSubmitted)
    }
}

/// Why a payout operation was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PayoutError {
    Validation(String),
    ChainNotTestnet {
        chain_id: i64,
    },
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
    /// The database store failed (connection, constraint or
    /// a stored value this packet cannot represent). The
    /// message is for server-side logs; the API layer maps
    /// it to a plain 500.
    Store(String),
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
            Self::Store(detail) => write!(f, "payout store error: {detail}"),
        }
    }
}

impl std::error::Error for PayoutError {}

#[cfg(test)]
mod tests;
