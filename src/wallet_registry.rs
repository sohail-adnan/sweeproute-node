//! Operator wallet registry (MVP2 item H), feature
//! `wallet-registry`, off by default.
//!
//! ONE registry holds every wallet identity the operator manages
//! centrally: per-rail fiat accounts (UPI, IBAN/SEPA, Pix and the
//! EMVCo QR schemes) and stablecoin wallets (the platform fee
//! wallet plus per-chain wallets). The registry stores public
//! identifiers only — a VPA, an IBAN, a Pix key, a QR-scheme
//! identifier or a public address. It never stores a secret, a
//! private key or seed material: secret-shaped identifiers are
//! rejected at registration, and custody stays wherever it already
//! lives (the operator's secret store / signer), never here.
//!
//! Verification is honest by construction. An entry's verification
//! is `none`, `attestation` (the operator attested the account is
//! theirs; recorded as attestation) or `bank_evidence` (a bank
//! evidence path supplied a reference). Only `bank_evidence` may
//! be labelled bank-verified; attestation is never promoted.
//!
//! The fee-wallet ledger (MVP2 feature train) does not own wallet
//! identity: it reads identity and status through the
//! [`WalletRegistryView`] trait implemented by this registry. If
//! the ledger packet merges after this one, it binds to that
//! trait; no second copy of wallet identity or status may be
//! built.
//!
//! Limits and pauses set by cloud admins arrive through the
//! existing signed-config channel as [`SignedWalletPolicy`]
//! payloads (the same field shape the cloud mirror emits). This
//! module applies a policy only after the signed-config gate has
//! verified it — signature verification stays in shared core —
//! and enforces a strictly increasing per-wallet epoch so a
//! replayed policy cannot unpause a wallet or raise a limit.
//! Local registry changes are operator actions: every mutation
//! takes the acting operator identity (supplied by the existing
//! session + Casbin path at the wiring layer) and appends an
//! audit entry naming that actor.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Fiat rails whose accounts the registry can hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Rail {
    /// India UPI virtual payment address.
    Upi,
    /// IBAN account (SEPA and other IBAN regions).
    Iban,
    /// Brazil Pix key.
    Pix,
    /// Thailand PromptPay (EMVCo).
    PromptPay,
    /// Vietnam VietQR (EMVCo).
    VietQr,
    /// Singapore PayNow (EMVCo).
    PayNow,
    /// Malaysia DuitNow (EMVCo).
    DuitNow,
    /// Philippines QR Ph (EMVCo).
    QrPh,
    /// Indonesia QRIS (EMVCo).
    Qris,
}

impl Rail {
    /// Stable wire name of the rail.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Upi => "upi",
            Self::Iban => "iban",
            Self::Pix => "pix",
            Self::PromptPay => "promptpay",
            Self::VietQr => "vietqr",
            Self::PayNow => "paynow",
            Self::DuitNow => "duitnow",
            Self::QrPh => "qrph",
            Self::Qris => "qris",
        }
    }
}

/// Role of a stablecoin wallet in the registry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StablecoinRole {
    /// The platform fee wallet: the prepaid on-chain fee wallet
    /// the approved MVP2 fiat fee model deducts from.
    FeeWallet,
    /// A per-chain operating wallet.
    ChainWallet,
}

/// Chain a stablecoin wallet lives on. Bitcoin and Solana entries
/// exist so the registry can hold those addresses when the
/// chains-bitcoin / chains-solana features are enabled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ChainKind {
    /// Base (EVM chain id 8453).
    Base,
    /// BNB Smart Chain (EVM chain id 56).
    Bsc,
    /// Bitcoin.
    Bitcoin,
    /// Solana.
    Solana,
}

impl ChainKind {
    /// Whether addresses on this chain are EVM `0x` addresses.
    #[must_use]
    pub fn is_evm(self) -> bool {
        matches!(self, Self::Base | Self::Bsc)
    }
    /// Stable wire name of the chain.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Base => "base",
            Self::Bsc => "bsc",
            Self::Bitcoin => "bitcoin",
            Self::Solana => "solana",
        }
    }
}

/// Scope of a registry entry. Native bank rails exist at both
/// levels: operator-scope entries belong to the operator, and
/// merchant-scope entries belong to one merchant (tenant/project)
/// and carry that ownership on the entry itself. The operator fee
/// wallet is operator-scope only: merchant fiat earnings never
/// touch it, and a fee-wallet entry at merchant scope is refused
/// at registration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "scope")]
pub enum WalletScope {
    /// Owned by the operator.
    Operator,
    /// Owned by one merchant (tenant/project).
    Merchant {
        /// The owning merchant id.
        merchant_id: String,
    },
}

impl WalletScope {
    /// Whether this scope may touch an entry of `entry_scope`.
    /// The operator scope may touch every entry; a merchant scope
    /// may touch only its own entries — never another merchant's.
    #[must_use]
    pub fn may_touch(&self, entry_scope: &WalletScope) -> bool {
        match self {
            Self::Operator => true,
            Self::Merchant { .. } => self == entry_scope,
        }
    }
}

/// What kind of wallet an entry is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum WalletKind {
    /// A fiat account on one rail.
    Fiat {
        /// The fiat rail.
        rail: Rail,
    },
    /// A stablecoin wallet on one chain.
    Stablecoin {
        /// Fee wallet or per-chain wallet.
        role: StablecoinRole,
        /// The wallet's chain.
        chain: ChainKind,
    },
}

/// How an entry's ownership was verified. `Attestation` is the
/// operator's own attestation and is never labelled bank-verified;
/// only `BankEvidence` is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "evidence")]
pub enum Verification {
    /// No verification recorded.
    None,
    /// Operator attestation, recorded as attestation only.
    Attestation {
        /// Who attested.
        by: String,
        /// Unix seconds of the attestation.
        at: u64,
    },
    /// Bank-evidence path verified the account.
    BankEvidence {
        /// Reference to the bank evidence (never the evidence
        /// document itself, and never a credential).
        evidence_ref: String,
        /// Unix seconds the evidence was recorded.
        at: u64,
    },
}

impl Verification {
    /// Honest wire label: attestation is labelled `attested`,
    /// never `bankVerified`.
    #[must_use]
    pub fn label(&self) -> &'static str {
        match self {
            Self::None => "unverified",
            Self::Attestation { .. } => "attested",
            Self::BankEvidence { .. } => "bankVerified",
        }
    }
}

/// Lifecycle status of a registry entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WalletStatus {
    /// Registered, not yet verified.
    Unverified,
    /// Verified, not yet enabled for payments.
    Verified,
    /// Enabled for payments, subject to limits.
    Active,
    /// Paused: payments are refused until unpaused.
    Paused,
}

impl WalletStatus {
    /// Stable wire name of the status.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Unverified => "unverified",
            Self::Verified => "verified",
            Self::Active => "active",
            Self::Paused => "paused",
        }
    }
}

/// One registry entry: a public identifier plus its status,
/// verification, limit and reporting flag. No secret material of
/// any kind is representable in this struct.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WalletEntry {
    /// Registry-unique wallet id.
    pub id: String,
    /// Operator scope, or the merchant (tenant/project) that owns
    /// this entry.
    pub scope: WalletScope,
    /// Fiat rail account or stablecoin wallet.
    pub kind: WalletKind,
    /// Public identifier: VPA, IBAN, Pix key, QR-scheme
    /// identifier or public chain address.
    pub identifier: String,
    /// ISO 4217 currency for fiat entries; the token symbol for
    /// stablecoin entries (for example `USDC`).
    pub currency: String,
    /// Lifecycle status.
    pub status: WalletStatus,
    /// Verification evidence state.
    pub verification: Verification,
    /// Per-payment limit in minor units, when one is set (by the
    /// operator locally or by signed config from the cloud).
    pub limit_minor: Option<u64>,
    /// Whether the operator enabled balance reporting for this
    /// wallet in heartbeats. Default off: status only.
    pub balance_reporting_enabled: bool,
    /// Highest signed-config policy epoch applied to this wallet.
    pub policy_epoch: u64,
}

/// Why a registry operation was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RegistryError {
    /// Identifier, id or currency failed validation.
    Invalid(String),
    /// The identifier looks like secret material (for example a
    /// bare 64-hex private key). Secrets never enter the registry.
    SecretLikeIdentifier,
    /// A wallet with this id already exists.
    Duplicate(String),
    /// No wallet with this id exists.
    NotFound(String),
    /// The requested status transition is not allowed.
    BadTransition {
        /// Current status.
        from: WalletStatus,
        /// Requested status.
        to: WalletStatus,
    },
    /// Verification was required but the evidence does not support
    /// the requested state.
    Unverified,
    /// A signed-config policy epoch did not increase.
    StalePolicyEpoch {
        /// Highest epoch already applied.
        applied: u64,
        /// Epoch that was refused.
        received: u64,
    },
    /// The wallet is paused.
    Paused(String),
    /// The wallet is not active.
    NotActive(String),
    /// A merchant scope tried to read or change an entry it does
    /// not own.
    ScopeDenied(String),
    /// The amount exceeds the wallet's per-payment limit.
    LimitExceeded {
        /// Configured limit in minor units.
        limit_minor: u64,
        /// Attempted amount in minor units.
        amount_minor: u64,
    },
}

impl std::fmt::Display for RegistryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Invalid(why) => write!(f, "invalid wallet entry: {why}"),
            Self::SecretLikeIdentifier => {
                write!(f, "identifier looks like secret material; refused")
            }
            Self::Duplicate(id) => write!(f, "wallet already registered: {id}"),
            Self::NotFound(id) => write!(f, "wallet not found: {id}"),
            Self::BadTransition { from, to } => write!(
                f,
                "wallet status transition {} -> {} is not allowed",
                from.as_str(),
                to.as_str()
            ),
            Self::Unverified => write!(f, "wallet verification does not support this state"),
            Self::StalePolicyEpoch { applied, received } => {
                write!(
                    f,
                    "policy epoch {received} does not exceed applied epoch {applied}"
                )
            }
            Self::Paused(id) => write!(f, "wallet is paused: {id}"),
            Self::NotActive(id) => write!(f, "wallet is not active: {id}"),
            Self::ScopeDenied(id) => {
                write!(f, "wallet is outside the caller's scope: {id}")
            }
            Self::LimitExceeded {
                limit_minor,
                amount_minor,
            } => write!(
                f,
                "amount {amount_minor} exceeds wallet limit {limit_minor}"
            ),
        }
    }
}

impl std::error::Error for RegistryError {}

/// One audited registry change. The actor is the real operator
/// identity for local actions, or `signed-config` for policies
/// that arrived through the signed-config channel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RegistryAuditEntry {
    /// Monotonic sequence within this registry's audit log.
    pub seq: u64,
    /// Who made the change.
    pub actor: String,
    /// Action name, for example `wallet.register`.
    pub action: String,
    /// Wallet the change applies to.
    pub wallet_id: String,
    /// Unix seconds of the change.
    pub at: u64,
    /// Human-readable detail.
    pub detail: String,
}

/// Wallet policy payload carried by the existing signed-config
/// channel. The cloud mirror emits exactly this shape; the node
/// applies it only after the signed-config gate has verified the
/// enclosing config, so this struct carries no signature of its
/// own and no secret of any kind.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SignedWalletPolicy {
    /// Wallet the policy applies to.
    pub wallet_id: String,
    /// Owning merchant id when the wallet is merchant-scoped;
    /// absent for operator-scope wallets. The policy binds only
    /// when it matches the entry's scope, so a policy can never
    /// be replayed across scopes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub merchant_id: Option<String>,
    /// New per-payment limit in minor units; `null` clears it.
    pub limit_minor: Option<u64>,
    /// Whether the wallet is paused by cloud policy.
    pub paused: bool,
    /// Policy epoch; must strictly increase per wallet.
    pub epoch: u64,
}

/// Read view the fee-wallet ledger (and any other consumer) uses
/// to read wallet identity and status FROM the registry instead
/// of owning a copy.
pub trait WalletRegistryView {
    /// Look up one entry by id.
    fn wallet(&self, id: &str) -> Option<&WalletEntry>;
    /// The stablecoin fee wallet entry, when one is registered.
    fn fee_wallet(&self) -> Option<&WalletEntry>;
    /// Whether a wallet may take a payment of `amount_minor`
    /// right now (active, not paused, within limit).
    fn check_payment(&self, id: &str, amount_minor: u64) -> Result<(), RegistryError>;
}

fn is_secret_like(identifier: &str) -> bool {
    let trimmed = identifier.trim();
    // A bare 64-character hex string is a private-key shape, not
    // a public identifier on any supported rail or chain.
    trimmed.len() == 64 && trimmed.bytes().all(|b| b.is_ascii_hexdigit())
}

fn validate_identifier(kind: WalletKind, identifier: &str) -> Result<(), RegistryError> {
    let id = identifier.trim();
    if id.is_empty() || id.len() > 128 || id.chars().any(char::is_whitespace) {
        return Err(RegistryError::Invalid(
            "identifier must be 1-128 characters without whitespace".into(),
        ));
    }
    if is_secret_like(id) {
        return Err(RegistryError::SecretLikeIdentifier);
    }
    match kind {
        WalletKind::Fiat { rail } => match rail {
            Rail::Upi => {
                if !id.contains('@') {
                    return Err(RegistryError::Invalid(
                        "UPI identifier must be a VPA containing '@'".into(),
                    ));
                }
            }
            Rail::Iban => {
                let compact_ok = id.len() >= 15
                    && id.len() <= 34
                    && id.bytes().all(|b| b.is_ascii_alphanumeric())
                    && id.as_bytes()[0].is_ascii_alphabetic()
                    && id.as_bytes()[1].is_ascii_alphabetic();
                if !compact_ok {
                    return Err(RegistryError::Invalid(
                        "IBAN must be 15-34 alphanumeric characters starting with a country code"
                            .into(),
                    ));
                }
            }
            _ => {}
        },
        WalletKind::Stablecoin { chain, .. } => {
            if chain.is_evm() {
                let hex = id.strip_prefix("0x").unwrap_or_default();
                if hex.len() != 40 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
                    return Err(RegistryError::Invalid(
                        "EVM wallet identifier must be a 0x address".into(),
                    ));
                }
            } else if id.len() < 26 {
                return Err(RegistryError::Invalid(
                    "chain wallet identifier is too short".into(),
                ));
            }
        }
    }
    Ok(())
}

fn validate_entry(entry: &WalletEntry) -> Result<(), RegistryError> {
    if entry.id.is_empty() || entry.id.len() > 64 {
        return Err(RegistryError::Invalid(
            "wallet id must be 1-64 characters".into(),
        ));
    }
    // Scope rules: merchant-scope entries are fiat rail identities
    // of that merchant only. Stablecoin wallets — above all the
    // operator fee wallet — are operator-scope only, so merchant
    // fiat earnings can never touch the fee wallet.
    if let WalletScope::Merchant { merchant_id } = &entry.scope {
        if merchant_id.trim().is_empty() || merchant_id.len() > 64 {
            return Err(RegistryError::Invalid(
                "merchant scope requires a merchant id of 1-64 characters".into(),
            ));
        }
        if !matches!(entry.kind, WalletKind::Fiat { .. }) {
            return Err(RegistryError::Invalid(
                "merchant-scope entries are fiat rail identities only; stablecoin wallets are operator-scope"
                    .into(),
            ));
        }
    }
    if entry.currency.is_empty() || entry.currency.len() > 8 {
        return Err(RegistryError::Invalid(
            "currency must be 1-8 characters".into(),
        ));
    }
    validate_identifier(entry.kind, &entry.identifier)
}

fn transition_allowed(from: WalletStatus, to: WalletStatus) -> bool {
    matches!(
        (from, to),
        (WalletStatus::Unverified, WalletStatus::Verified)
            | (WalletStatus::Verified, WalletStatus::Active)
            | (WalletStatus::Active, WalletStatus::Paused)
            | (WalletStatus::Paused, WalletStatus::Active)
    )
}

/// The operator wallet registry: entries plus an append-only
/// audit log of every change.
#[derive(Debug, Default, Clone)]
pub struct WalletRegistry {
    entries: BTreeMap<String, WalletEntry>,
    audit: Vec<RegistryAuditEntry>,
}

impl WalletRegistry {
    /// An empty registry.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// All audit entries, in order.
    #[must_use]
    pub fn audit(&self) -> &[RegistryAuditEntry] {
        &self.audit
    }

    /// All entries, ordered by wallet id.
    pub fn entries(&self) -> impl Iterator<Item = &WalletEntry> {
        self.entries.values()
    }

    /// Look up one entry as seen by `scope`: a merchant scope
    /// sees only its own entries, so another merchant's entry is
    /// indistinguishable from a missing one.
    #[must_use]
    pub fn wallet_scoped(&self, scope: &WalletScope, id: &str) -> Option<&WalletEntry> {
        self.entries
            .get(id)
            .filter(|entry| scope.may_touch(&entry.scope))
    }

    /// All entries visible to `scope`, ordered by wallet id.
    pub fn entries_scoped<'a>(
        &'a self,
        scope: &'a WalletScope,
    ) -> impl Iterator<Item = &'a WalletEntry> + 'a {
        self.entries
            .values()
            .filter(move |entry| scope.may_touch(&entry.scope))
    }

    /// The merchant (tenant/project) that owns an entry, resolved
    /// from the registry by wallet id. Fee-deduction records name
    /// merchant + invoice; this is the lookup that makes the
    /// merchant identity behind a wallet id resolvable. Returns
    /// `None` for operator-scope and unknown wallets.
    #[must_use]
    pub fn merchant_of(&self, wallet_id: &str) -> Option<&str> {
        match self.entries.get(wallet_id).map(|entry| &entry.scope) {
            Some(WalletScope::Merchant { merchant_id }) => Some(merchant_id.as_str()),
            _ => None,
        }
    }

    /// Change a wallet's status as `scope`. A merchant scope may
    /// only change its own entries; the session + Casbin wiring
    /// supplies the caller's scope, and this check is the
    /// registry-level backstop so one merchant can never pause,
    /// activate or otherwise change another merchant's wallet.
    pub fn set_status_scoped(
        &mut self,
        actor: &str,
        scope: &WalletScope,
        wallet_id: &str,
        to: WalletStatus,
        at: u64,
    ) -> Result<(), RegistryError> {
        let entry = self
            .entries
            .get(wallet_id)
            .ok_or_else(|| RegistryError::NotFound(wallet_id.to_string()))?;
        if !scope.may_touch(&entry.scope) {
            return Err(RegistryError::ScopeDenied(wallet_id.to_string()));
        }
        self.set_status(actor, wallet_id, to, at)
    }

    fn record(&mut self, actor: &str, action: &str, wallet_id: &str, at: u64, detail: String) {
        let seq = self.audit.len() as u64 + 1;
        self.audit.push(RegistryAuditEntry {
            seq,
            actor: actor.to_string(),
            action: action.to_string(),
            wallet_id: wallet_id.to_string(),
            at,
            detail,
        });
    }

    /// Register a new wallet. New entries always start
    /// `Unverified`; verification and activation are separate
    /// audited steps so no entry can be born active.
    pub fn register(
        &mut self,
        actor: &str,
        mut entry: WalletEntry,
        at: u64,
    ) -> Result<(), RegistryError> {
        validate_entry(&entry)?;
        if self.entries.contains_key(&entry.id) {
            return Err(RegistryError::Duplicate(entry.id));
        }
        entry.status = WalletStatus::Unverified;
        entry.policy_epoch = 0;
        let id = entry.id.clone();
        self.record(
            actor,
            "wallet.register",
            &id,
            at,
            format!("registered {}", entry.identifier),
        );
        self.entries.insert(id, entry);
        Ok(())
    }

    /// Record verification evidence for a wallet. Attestation is
    /// stored as attestation; bank verification requires a bank
    /// evidence reference and is the only path that sets
    /// [`Verification::BankEvidence`].
    pub fn set_verification(
        &mut self,
        actor: &str,
        wallet_id: &str,
        verification: Verification,
        at: u64,
    ) -> Result<(), RegistryError> {
        if let Verification::BankEvidence { evidence_ref, .. } = &verification {
            if evidence_ref.trim().is_empty() {
                return Err(RegistryError::Invalid(
                    "bank verification requires a bank evidence reference".into(),
                ));
            }
        }
        let entry = self
            .entries
            .get_mut(wallet_id)
            .ok_or_else(|| RegistryError::NotFound(wallet_id.to_string()))?;
        let label = verification.label();
        entry.verification = verification;
        self.record(actor, "wallet.verify", wallet_id, at, label.to_string());
        Ok(())
    }

    /// Move a wallet to a new lifecycle status, enforcing the
    /// allowed transitions. Moving to `Verified` requires some
    /// verification evidence (attestation or bank evidence).
    pub fn set_status(
        &mut self,
        actor: &str,
        wallet_id: &str,
        to: WalletStatus,
        at: u64,
    ) -> Result<(), RegistryError> {
        let entry = self
            .entries
            .get_mut(wallet_id)
            .ok_or_else(|| RegistryError::NotFound(wallet_id.to_string()))?;
        if !transition_allowed(entry.status, to) {
            return Err(RegistryError::BadTransition {
                from: entry.status,
                to,
            });
        }
        if to == WalletStatus::Verified && entry.verification == Verification::None {
            return Err(RegistryError::Unverified);
        }
        let from = entry.status;
        entry.status = to;
        self.record(
            actor,
            "wallet.status",
            wallet_id,
            at,
            format!("{} -> {}", from.as_str(), to.as_str()),
        );
        Ok(())
    }

    /// Apply a wallet policy that arrived through the verified
    /// signed-config channel. Sets the limit and the pause state
    /// and records the change under the `signed-config` actor.
    /// A paused wallet leaves `Active`; unpausing returns it to
    /// `Active` only if it was active before the policy pause —
    /// a policy can never activate an unverified wallet.
    pub fn apply_signed_policy(
        &mut self,
        policy: &SignedWalletPolicy,
        at: u64,
    ) -> Result<(), RegistryError> {
        let entry = self
            .entries
            .get_mut(&policy.wallet_id)
            .ok_or_else(|| RegistryError::NotFound(policy.wallet_id.clone()))?;
        // The policy's merchant scope must match the entry's
        // scope exactly: a policy for one merchant's wallet can
        // never bind to another merchant's or the operator's.
        let policy_scope = match &policy.merchant_id {
            Some(merchant_id) => WalletScope::Merchant {
                merchant_id: merchant_id.clone(),
            },
            None => WalletScope::Operator,
        };
        if policy_scope != entry.scope {
            return Err(RegistryError::ScopeDenied(policy.wallet_id.clone()));
        }
        if policy.epoch <= entry.policy_epoch {
            return Err(RegistryError::StalePolicyEpoch {
                applied: entry.policy_epoch,
                received: policy.epoch,
            });
        }
        entry.policy_epoch = policy.epoch;
        entry.limit_minor = policy.limit_minor;
        if policy.paused && entry.status == WalletStatus::Active {
            entry.status = WalletStatus::Paused;
        } else if !policy.paused && entry.status == WalletStatus::Paused {
            entry.status = WalletStatus::Active;
        }
        self.record(
            "signed-config",
            "wallet.policy",
            &policy.wallet_id,
            at,
            format!(
                "epoch {} limit {:?} paused {}",
                policy.epoch, policy.limit_minor, policy.paused
            ),
        );
        Ok(())
    }
}

impl WalletRegistryView for WalletRegistry {
    fn wallet(&self, id: &str) -> Option<&WalletEntry> {
        self.entries.get(id)
    }

    fn fee_wallet(&self) -> Option<&WalletEntry> {
        // Operator-scope only: registration refuses a merchant-
        // scope fee wallet, and this lookup double-checks so a
        // merchant entry can never be resolved as the fee wallet.
        self.entries.values().find(|entry| {
            entry.scope == WalletScope::Operator
                && matches!(
                    entry.kind,
                    WalletKind::Stablecoin {
                        role: StablecoinRole::FeeWallet,
                        ..
                    }
                )
        })
    }

    fn check_payment(&self, id: &str, amount_minor: u64) -> Result<(), RegistryError> {
        let entry = self
            .entries
            .get(id)
            .ok_or_else(|| RegistryError::NotFound(id.to_string()))?;
        match entry.status {
            WalletStatus::Paused => return Err(RegistryError::Paused(id.to_string())),
            WalletStatus::Active => {}
            _ => return Err(RegistryError::NotActive(id.to_string())),
        }
        if let Some(limit) = entry.limit_minor {
            if amount_minor > limit {
                return Err(RegistryError::LimitExceeded {
                    limit_minor: limit,
                    amount_minor,
                });
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
