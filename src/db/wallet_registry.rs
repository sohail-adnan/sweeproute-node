//! Database layer for the operator wallet registry
//! (features `fiat` + `wallet-registry`, migration 0032).
//!
//! The registry itself (`crate::wallet_registry`) is a pure
//! in-memory module; this file is its durable home. Two
//! operations only:
//! - [`NodeDb::load_wallet_registry`] reads the four registry
//!   tables at boot and rebuilds the registry exactly as it
//!   was when the node stopped. Unknown vocabulary in any
//!   enum-shaped column fails the load: a registry that
//!   cannot be read back whole must stop the boot, never
//!   start empty over a populated fee ledger.
//! - [`NodeDb::sync_wallet_registry`] writes a full registry
//!   snapshot through in one transaction. Entries are
//!   upserted by wallet id; the three append-only ledgers
//!   insert by sequence number with conflicts ignored, and a
//!   fee pull's settlement columns are the one update an
//!   insert may apply to an existing row (settlement is the
//!   only post-insert mutation the registry ever makes). The
//!   sync is therefore idempotent and safe to run after every
//!   mutation, from any caller, in any order relative to
//!   other syncs of the same snapshot lineage.
//!
//! [`WalletRegistryPersister`] is the blocking bridge the
//! synchronous fee gate uses to reach the async sync: the
//! gate's callers include a plain function value (the Gmail
//! poller's fee-gate seam) that cannot await, so — following
//! the worker-thread shape the OpenBao secret provider
//! already uses for the same problem — a dedicated thread
//! owns a current-thread runtime and its own small pool,
//! callers hand it a snapshot over a channel and wait for
//! the reply. No caller ever blocks on a runtime it is
//! itself running on.

use std::sync::mpsc::{channel, Receiver, Sender};

use super::{NodeDb, Row};
use crate::wallet_registry::{
    ChainKind, FeePullRecord, FeeSettlement, FeeSource, FeeSweepAttempt, FeeSweepOutcome, Rail,
    RegistryAuditEntry, StoredFxRate, Verification, WalletEntry, WalletKind, WalletRegistry,
    WalletScope, WalletStatus,
};

const ENTRY_COLUMNS: &str = "wallet_id, scope, tenant_id, merchant_id, kind, rail, chain, \
    identifier, currency, status, verification, verification_by, verification_ref, \
    verification_at, limit_minor, allowance_cap_minor, allowance_remaining_minor, \
    allowance_reporting_enabled, fee_sweep_threshold_minor, fee_sweep_hard_cap_minor, \
    policy_epoch";

const PULL_COLUMNS: &str = "seq, tenant_id, wallet_id, payer_party, merchant_id, invoice_id, \
    amount_minor, fx_provider, fx_rate_date, fx_fetched_at, fx_rate, source, \
    settlement_tx_ref, settlement_at, at";

fn bad_row(column: &str, found: String) -> sqlx::Error {
    sqlx::Error::Decode(Box::new(std::io::Error::new(
        std::io::ErrorKind::InvalidData,
        format!("wallet registry column {column} holds an unreadable value: {found}"),
    )))
}

fn as_i64(column: &str, value: u64) -> Result<i64, sqlx::Error> {
    i64::try_from(value).map_err(|_| bad_row(column, value.to_string()))
}

fn as_u64(column: &str, value: i64) -> Result<u64, sqlx::Error> {
    u64::try_from(value).map_err(|_| bad_row(column, value.to_string()))
}

fn present<T>(column: &str, value: Option<T>) -> Result<T, sqlx::Error> {
    value.ok_or_else(|| bad_row(column, "missing payload".to_string()))
}

fn rail_of(name: &str) -> Result<Rail, sqlx::Error> {
    match name {
        "upi" => Ok(Rail::Upi),
        "iban" => Ok(Rail::Iban),
        "pix" => Ok(Rail::Pix),
        "promptpay" => Ok(Rail::PromptPay),
        "vietqr" => Ok(Rail::VietQr),
        "paynow" => Ok(Rail::PayNow),
        "duitnow" => Ok(Rail::DuitNow),
        "qrph" => Ok(Rail::QrPh),
        "qris" => Ok(Rail::Qris),
        other => Err(bad_row("rail", other.to_string())),
    }
}

fn chain_of(name: &str) -> Result<ChainKind, sqlx::Error> {
    match name {
        "base" => Ok(ChainKind::Base),
        "bsc" => Ok(ChainKind::Bsc),
        "bitcoin" => Ok(ChainKind::Bitcoin),
        "solana" => Ok(ChainKind::Solana),
        other => Err(bad_row("chain", other.to_string())),
    }
}

fn status_of(name: &str) -> Result<WalletStatus, sqlx::Error> {
    match name {
        "unverified" => Ok(WalletStatus::Unverified),
        "verified" => Ok(WalletStatus::Verified),
        "active" => Ok(WalletStatus::Active),
        "paused" => Ok(WalletStatus::Paused),
        other => Err(bad_row("status", other.to_string())),
    }
}

fn entry_from_row(row: &sqlx::postgres::PgRow) -> Result<WalletEntry, sqlx::Error> {
    let tenant_id: Option<uuid::Uuid> = row.get("tenant_id");
    let scope = match row.get::<String, _>("scope").as_str() {
        "operator" => WalletScope::Operator { tenant_id },
        "merchant" => WalletScope::Merchant {
            merchant_id: present("merchant_id", row.get::<Option<String>, _>("merchant_id"))?,
            tenant_id,
        },
        other => return Err(bad_row("scope", other.to_string())),
    };
    let kind = match row.get::<String, _>("kind").as_str() {
        "fiat" => WalletKind::Fiat {
            rail: rail_of(&present("rail", row.get::<Option<String>, _>("rail"))?)?,
        },
        "stablecoin" => WalletKind::Stablecoin {
            chain: chain_of(&present("chain", row.get::<Option<String>, _>("chain"))?)?,
        },
        other => return Err(bad_row("kind", other.to_string())),
    };
    let verification_at = row.get::<Option<i64>, _>("verification_at");
    let verification = match row.get::<String, _>("verification").as_str() {
        "none" => Verification::None,
        "attestation" => Verification::Attestation {
            by: present(
                "verification_by",
                row.get::<Option<String>, _>("verification_by"),
            )?,
            at: as_u64(
                "verification_at",
                present("verification_at", verification_at)?,
            )?,
        },
        "bank_evidence" => Verification::BankEvidence {
            evidence_ref: present(
                "verification_ref",
                row.get::<Option<String>, _>("verification_ref"),
            )?,
            at: as_u64(
                "verification_at",
                present("verification_at", verification_at)?,
            )?,
        },
        other => return Err(bad_row("verification", other.to_string())),
    };
    let opt_u64 = |column: &str| -> Result<Option<u64>, sqlx::Error> {
        match row.get::<Option<i64>, _>(column) {
            Some(value) => as_u64(column, value).map(Some),
            None => Ok(None),
        }
    };
    Ok(WalletEntry {
        id: row.get("wallet_id"),
        scope,
        kind,
        identifier: row.get("identifier"),
        currency: row.get("currency"),
        status: status_of(&row.get::<String, _>("status"))?,
        verification,
        limit_minor: opt_u64("limit_minor")?,
        allowance_cap_minor: opt_u64("allowance_cap_minor")?,
        allowance_remaining_minor: opt_u64("allowance_remaining_minor")?,
        allowance_reporting_enabled: row.get("allowance_reporting_enabled"),
        fee_sweep_threshold_minor: opt_u64("fee_sweep_threshold_minor")?,
        fee_sweep_hard_cap_minor: opt_u64("fee_sweep_hard_cap_minor")?,
        policy_epoch: as_u64("policy_epoch", row.get::<i64, _>("policy_epoch"))?,
    })
}

fn pull_from_row(row: &sqlx::postgres::PgRow) -> Result<FeePullRecord, sqlx::Error> {
    let fx = match row.get::<Option<String>, _>("fx_provider") {
        Some(provider) => Some(StoredFxRate {
            provider,
            rate_date: present("fx_rate_date", row.get::<Option<String>, _>("fx_rate_date"))?,
            fetched_at: as_u64(
                "fx_fetched_at",
                present("fx_fetched_at", row.get::<Option<i64>, _>("fx_fetched_at"))?,
            )?,
            rate: present("fx_rate", row.get::<Option<String>, _>("fx_rate"))?,
        }),
        None => None,
    };
    let settlement = match row.get::<Option<String>, _>("settlement_tx_ref") {
        Some(sweep_tx_ref) => Some(FeeSettlement {
            sweep_tx_ref,
            settled_at: as_u64(
                "settlement_at",
                present("settlement_at", row.get::<Option<i64>, _>("settlement_at"))?,
            )?,
        }),
        None => None,
    };
    let source = match row.get::<String, _>("source").as_str() {
        "fiat_allowance_pull" => FeeSource::FiatAllowancePull,
        "crypto_sweep_accrual" => FeeSource::CryptoSweepAccrual,
        other => return Err(bad_row("source", other.to_string())),
    };
    Ok(FeePullRecord {
        seq: as_u64("seq", row.get::<i64, _>("seq"))?,
        tenant_id: row.get("tenant_id"),
        wallet_id: row.get("wallet_id"),
        payer_party: row.get("payer_party"),
        merchant_id: row.get("merchant_id"),
        invoice_id: row.get("invoice_id"),
        amount_minor: as_u64("amount_minor", row.get::<i64, _>("amount_minor"))?,
        fx,
        source,
        settlement,
        at: as_u64("at", row.get::<i64, _>("at"))?,
    })
}

impl NodeDb {
    pub(crate) async fn upsert_wallet_registry_entry_tx(
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        entry: &WalletEntry,
    ) -> Result<(), sqlx::Error> {
        let (scope, tenant_id, merchant_id) = match &entry.scope {
            WalletScope::Operator { tenant_id } => ("operator", *tenant_id, None),
            WalletScope::Merchant {
                merchant_id,
                tenant_id,
            } => ("merchant", *tenant_id, Some(merchant_id.as_str())),
        };
        let (kind, rail, chain) = match &entry.kind {
            WalletKind::Fiat { rail } => ("fiat", Some(rail.as_str()), None),
            WalletKind::Stablecoin { chain } => ("stablecoin", None, Some(chain.as_str())),
        };
        let (verification, v_by, v_ref, v_at) = match &entry.verification {
            Verification::None => ("none", None, None, None),
            Verification::Attestation { by, at } => (
                "attestation",
                Some(by.as_str()),
                None,
                Some(as_i64("verification_at", *at)?),
            ),
            Verification::BankEvidence { evidence_ref, at } => (
                "bank_evidence",
                None,
                Some(evidence_ref.as_str()),
                Some(as_i64("verification_at", *at)?),
            ),
        };
        let opt = |column: &str, value: Option<u64>| -> Result<Option<i64>, sqlx::Error> {
            value.map(|v| as_i64(column, v)).transpose()
        };
        sqlx::query(&format!(
            "INSERT INTO wallet_registry_entries ({ENTRY_COLUMNS}) VALUES \
             ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, \
              $16, $17, $18, $19, $20, $21) \
             ON CONFLICT (wallet_id) DO UPDATE SET \
               scope = EXCLUDED.scope, tenant_id = EXCLUDED.tenant_id, \
               merchant_id = EXCLUDED.merchant_id, \
               kind = EXCLUDED.kind, rail = EXCLUDED.rail, chain = EXCLUDED.chain, \
               identifier = EXCLUDED.identifier, currency = EXCLUDED.currency, \
               status = EXCLUDED.status, verification = EXCLUDED.verification, \
               verification_by = EXCLUDED.verification_by, \
               verification_ref = EXCLUDED.verification_ref, \
               verification_at = EXCLUDED.verification_at, \
               limit_minor = EXCLUDED.limit_minor, \
               allowance_cap_minor = EXCLUDED.allowance_cap_minor, \
               allowance_remaining_minor = EXCLUDED.allowance_remaining_minor, \
               allowance_reporting_enabled = EXCLUDED.allowance_reporting_enabled, \
               fee_sweep_threshold_minor = EXCLUDED.fee_sweep_threshold_minor, \
               fee_sweep_hard_cap_minor = EXCLUDED.fee_sweep_hard_cap_minor, \
               policy_epoch = EXCLUDED.policy_epoch"
        ))
        .bind(&entry.id)
        .bind(scope)
        .bind(tenant_id)
        .bind(merchant_id)
        .bind(kind)
        .bind(rail)
        .bind(chain)
        .bind(&entry.identifier)
        .bind(&entry.currency)
        .bind(entry.status.as_str())
        .bind(verification)
        .bind(v_by)
        .bind(v_ref)
        .bind(v_at)
        .bind(opt("limit_minor", entry.limit_minor)?)
        .bind(opt("allowance_cap_minor", entry.allowance_cap_minor)?)
        .bind(opt(
            "allowance_remaining_minor",
            entry.allowance_remaining_minor,
        )?)
        .bind(entry.allowance_reporting_enabled)
        .bind(opt(
            "fee_sweep_threshold_minor",
            entry.fee_sweep_threshold_minor,
        )?)
        .bind(opt(
            "fee_sweep_hard_cap_minor",
            entry.fee_sweep_hard_cap_minor,
        )?)
        .bind(as_i64("policy_epoch", entry.policy_epoch)?)
        .execute(&mut **tx)
        .await?;
        Ok(())
    }

    pub(crate) async fn insert_wallet_registry_audit_tx(
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        entry: &RegistryAuditEntry,
    ) -> Result<(), sqlx::Error> {
        sqlx::query(
            "INSERT INTO wallet_registry_audit (seq, tenant_id, actor, action, wallet_id, at, detail) \
             VALUES ($1, $2, $3, $4, $5, $6, $7) ON CONFLICT (seq) DO NOTHING",
        )
        .bind(as_i64("seq", entry.seq)?)
        .bind(entry.tenant_id)
        .bind(&entry.actor)
        .bind(&entry.action)
        .bind(&entry.wallet_id)
        .bind(as_i64("at", entry.at)?)
        .bind(&entry.detail)
        .execute(&mut **tx)
        .await?;
        Ok(())
    }

    pub(crate) async fn next_wallet_registry_audit_seq_tx(
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    ) -> Result<u64, sqlx::Error> {
        let next_seq: i64 =
            sqlx::query_scalar("SELECT COALESCE(MAX(seq), 0) + 1 FROM wallet_registry_audit")
                .fetch_one(&mut **tx)
                .await?;
        as_u64("seq", next_seq)
    }

    /// Rebuild the wallet registry from its four tables
    /// (migration 0032). Empty tables rebuild an empty
    /// registry, so a fresh install boots exactly as it did
    /// before persistence existed.
    pub async fn load_wallet_registry(&self) -> Result<WalletRegistry, sqlx::Error> {
        let entry_rows = sqlx::query(&format!(
            "SELECT {ENTRY_COLUMNS} FROM wallet_registry_entries ORDER BY wallet_id"
        ))
        .fetch_all(&self.pool)
        .await?;
        let mut entries = Vec::with_capacity(entry_rows.len());
        for row in &entry_rows {
            entries.push(entry_from_row(row)?);
        }
        let audit_rows = sqlx::query(
            "SELECT seq, tenant_id, actor, action, wallet_id, at, detail \
             FROM wallet_registry_audit ORDER BY seq",
        )
        .fetch_all(&self.pool)
        .await?;
        let mut audit = Vec::with_capacity(audit_rows.len());
        for row in &audit_rows {
            audit.push(RegistryAuditEntry {
                seq: as_u64("seq", row.get::<i64, _>("seq"))?,
                tenant_id: row.get("tenant_id"),
                actor: row.get("actor"),
                action: row.get("action"),
                wallet_id: row.get("wallet_id"),
                at: as_u64("at", row.get::<i64, _>("at"))?,
                detail: row.get("detail"),
            });
        }
        let pull_rows = sqlx::query(&format!(
            "SELECT {PULL_COLUMNS} FROM wallet_registry_fee_pulls ORDER BY seq"
        ))
        .fetch_all(&self.pool)
        .await?;
        let mut fee_pulls = Vec::with_capacity(pull_rows.len());
        for row in &pull_rows {
            fee_pulls.push(pull_from_row(row)?);
        }
        let attempt_rows = sqlx::query(
            "SELECT seq, tenant_id, wallet_id, collector, amount_minor, outcome, outcome_detail, at \
             FROM wallet_registry_fee_sweep_attempts ORDER BY seq",
        )
        .fetch_all(&self.pool)
        .await?;
        let mut attempts = Vec::with_capacity(attempt_rows.len());
        for row in &attempt_rows {
            let detail = row.get::<String, _>("outcome_detail");
            let outcome = match row.get::<String, _>("outcome").as_str() {
                "succeeded" => FeeSweepOutcome::Succeeded {
                    sweep_tx_ref: detail,
                },
                "failed" => FeeSweepOutcome::Failed { reason: detail },
                other => return Err(bad_row("outcome", other.to_string())),
            };
            attempts.push(FeeSweepAttempt {
                seq: as_u64("seq", row.get::<i64, _>("seq"))?,
                tenant_id: row.get("tenant_id"),
                wallet_id: row.get("wallet_id"),
                collector: row.get("collector"),
                amount_minor: as_u64("amount_minor", row.get::<i64, _>("amount_minor"))?,
                outcome,
                at: as_u64("at", row.get::<i64, _>("at"))?,
            });
        }
        Ok(WalletRegistry::from_parts(
            entries, audit, fee_pulls, attempts,
        ))
    }

    /// Write one full registry snapshot through to its four
    /// tables in a single transaction (see the module note
    /// for why the upsert shapes make this idempotent).
    pub async fn sync_wallet_registry(&self, registry: &WalletRegistry) -> Result<(), sqlx::Error> {
        let mut tx = self.pool.begin().await?;
        for entry in registry.entries() {
            Self::upsert_wallet_registry_entry_tx(&mut tx, entry).await?;
        }
        for entry in registry.audit() {
            Self::insert_wallet_registry_audit_tx(&mut tx, entry).await?;
        }
        for pull in registry.fee_pulls() {
            let (fx_provider, fx_rate_date, fx_fetched_at, fx_rate_text) = match &pull.fx {
                Some(fx) => (
                    Some(fx.provider.as_str()),
                    Some(fx.rate_date.as_str()),
                    Some(as_i64("fx_fetched_at", fx.fetched_at)?),
                    Some(fx.rate.as_str()),
                ),
                None => (None, None, None, None),
            };
            let (settle_ref, settle_at) = match &pull.settlement {
                Some(settlement) => (
                    Some(settlement.sweep_tx_ref.as_str()),
                    Some(as_i64("settlement_at", settlement.settled_at)?),
                ),
                None => (None, None),
            };
            sqlx::query(&format!(
                "INSERT INTO wallet_registry_fee_pulls ({PULL_COLUMNS}) VALUES \
                 ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15) \
                 ON CONFLICT (seq) DO UPDATE SET \
                   settlement_tx_ref = EXCLUDED.settlement_tx_ref, \
                   settlement_at = EXCLUDED.settlement_at"
            ))
            .bind(as_i64("seq", pull.seq)?)
            .bind(pull.tenant_id)
            .bind(&pull.wallet_id)
            .bind(&pull.payer_party)
            .bind(&pull.merchant_id)
            .bind(&pull.invoice_id)
            .bind(as_i64("amount_minor", pull.amount_minor)?)
            .bind(fx_provider)
            .bind(fx_rate_date)
            .bind(fx_fetched_at)
            .bind(fx_rate_text)
            .bind(match pull.source {
                FeeSource::FiatAllowancePull => "fiat_allowance_pull",
                FeeSource::CryptoSweepAccrual => "crypto_sweep_accrual",
            })
            .bind(settle_ref)
            .bind(settle_at)
            .bind(as_i64("at", pull.at)?)
            .execute(&mut *tx)
            .await?;
        }
        for attempt in registry.fee_sweep_attempts() {
            let (outcome, detail) = match &attempt.outcome {
                FeeSweepOutcome::Succeeded { sweep_tx_ref } => ("succeeded", sweep_tx_ref.as_str()),
                FeeSweepOutcome::Failed { reason } => ("failed", reason.as_str()),
            };
            sqlx::query(
                "INSERT INTO wallet_registry_fee_sweep_attempts \
                 (seq, tenant_id, wallet_id, collector, amount_minor, outcome, outcome_detail, at) \
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8) ON CONFLICT (seq) DO NOTHING",
            )
            .bind(as_i64("seq", attempt.seq)?)
            .bind(attempt.tenant_id)
            .bind(&attempt.wallet_id)
            .bind(&attempt.collector)
            .bind(as_i64("amount_minor", attempt.amount_minor)?)
            .bind(outcome)
            .bind(detail)
            .bind(as_i64("at", attempt.at)?)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await
    }
}

enum PersistRequest {
    SyncAll {
        snapshot: WalletRegistry,
        reply: Sender<Result<(), String>>,
    },
}

/// Blocking bridge to [`NodeDb::sync_wallet_registry`] for
/// the registry's synchronous callers (above all the fee
/// gate, whose Gmail-poller seam is a plain function value
/// and cannot await). Owns one worker thread running its
/// own runtime and pool, on the same shape as the OpenBao
/// secret provider's worker. Construction performs the
/// connection on the worker and reports the outcome before
/// returning: a persister that cannot reach the database
/// fails construction, and the caller (node startup) fails
/// closed on it.
pub struct WalletRegistryPersister {
    requests: Sender<PersistRequest>,
}

impl WalletRegistryPersister {
    /// Spawn the worker thread and connect its pool.
    pub fn new(database_url: &str) -> Result<Self, String> {
        let (init_reply_tx, init_reply_rx) = channel::<Result<(), String>>();
        let (requests_tx, requests_rx) = channel::<PersistRequest>();
        let url = database_url.to_string();
        std::thread::Builder::new()
            .name("sweeproute-wallet-registry-persist".to_string())
            .spawn(move || persister_main(&url, requests_rx, init_reply_tx))
            .map_err(|e| format!("failed to spawn wallet registry persist thread: {e}"))?;
        match init_reply_rx.recv() {
            Ok(Ok(())) => Ok(Self {
                requests: requests_tx,
            }),
            Ok(Err(e)) => Err(e),
            Err(_) => Err("wallet registry persist thread exited before connecting".to_string()),
        }
    }

    /// Write one registry snapshot through and wait until
    /// the write has committed (or failed). This is the
    /// write-through point: when it returns Ok, the snapshot
    /// is durable.
    pub fn sync_blocking(&self, snapshot: WalletRegistry) -> Result<(), String> {
        let (reply_tx, reply_rx) = channel();
        self.requests
            .send(PersistRequest::SyncAll {
                snapshot,
                reply: reply_tx,
            })
            .map_err(|_| "wallet registry persist thread is not running".to_string())?;
        reply_rx
            .recv()
            .map_err(|_| "wallet registry persist thread dropped the request".to_string())?
    }
}

fn persister_main(
    database_url: &str,
    requests: Receiver<PersistRequest>,
    init_reply: Sender<Result<(), String>>,
) {
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            let _ = init_reply.send(Err(format!(
                "failed to build wallet registry persist runtime: {e}"
            )));
            return;
        }
    };
    runtime.block_on(async move {
        let db = match NodeDb::connect(database_url, 2).await {
            Ok(db) => db,
            Err(e) => {
                let _ = init_reply.send(Err(format!(
                    "wallet registry persist pool failed to connect: {e}"
                )));
                return;
            }
        };
        if init_reply.send(Ok(())).is_err() {
            return;
        }
        while let Ok(request) = requests.recv() {
            match request {
                PersistRequest::SyncAll { snapshot, reply } => {
                    let outcome = db
                        .sync_wallet_registry(&snapshot)
                        .await
                        .map_err(|e| format!("wallet registry sync failed: {e}"));
                    let _ = reply.send(outcome);
                }
            }
        }
    });
}
