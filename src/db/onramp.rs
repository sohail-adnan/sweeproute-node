//! Embedded on-ramp persistence (feature `onramp-embed`,
//! migration 0026): sessions bound to unified checkouts, the
//! provider-webhook idempotency store, and the watcher-side
//! arrival recording + reconcile that closes checkouts.
//!
//! The money rule of this module: a provider claim never closes
//! anything. `apply_onramp_webhook` only moves the session's
//! claim state; `reconcile_onramp_arrivals` closes the checkout,
//! and only for an arrival the watcher observed on chain at the
//! required confirmation depth, classified by the existing
//! partial-payment policy (`checkout_partial::classify_payment`)
//! and closed through the existing exactly-once close
//! (`close_unified_checkout`, via `card_onramp`).

use super::{NodeDb, OffsetDateTime, Row, Uuid};
use crate::checkout_partial::{classify_payment, PaymentClassification};
use crate::onramp_embed::{apply_provider_status, ProviderOrder, SessionStatus};

/// One on-ramp session row. Amounts stay TEXT (u128-safe), the
/// house pattern used for payment amounts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OnrampSessionRecord {
    pub id: Uuid,
    pub unified_checkout_id: Uuid,
    pub payment_id: Uuid,
    pub project_id: Uuid,
    pub tenant_id: Uuid,
    pub provider: String,
    pub provider_order_id: Option<String>,
    pub destination_address: String,
    pub chain_id: i64,
    pub token_address: String,
    pub asset: String,
    pub fiat_currency: String,
    pub fiat_amount_minor: i64,
    pub expected_crypto_minor: String,
    pub delivered_crypto_minor: Option<String>,
    pub provider_claimed_minor: Option<String>,
    pub claim_mismatch: bool,
    pub fee_bearer: String,
    pub status: String,
    pub arrival_tx_hash: Option<String>,
    pub arrival_log_index: Option<i64>,
    pub arrival_block: Option<i64>,
    pub arrival_at: Option<OffsetDateTime>,
    pub arrival_confirmed: bool,
    pub settled_unarrived: bool,
    pub reorg_after_close: bool,
    pub excess_minor: Option<String>,
    pub shortfall_minor: Option<String>,
    pub widget_url: Option<String>,
    pub widget_expires_at: Option<OffsetDateTime>,
    pub expires_at: OffsetDateTime,
    pub created_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
}

/// Everything a session is created with, snapshotted from the
/// checkout, the payment and the fiat invoice at create time.
#[derive(Debug, Clone)]
pub struct NewOnrampSession {
    pub unified_checkout_id: Uuid,
    pub payment_id: Uuid,
    pub project_id: Uuid,
    pub tenant_id: Uuid,
    pub provider: String,
    pub destination_address: String,
    pub chain_id: i64,
    pub token_address: String,
    pub asset: String,
    pub fiat_currency: String,
    pub fiat_amount_minor: i64,
    pub expected_crypto_minor: String,
    pub fee_bearer: String,
    pub expires_at: OffsetDateTime,
}

/// A create attempt: the row, and whether THIS call made it
/// (false when a live session already existed and was returned).
#[derive(Debug, Clone)]
pub struct CreateOnrampOutcome {
    pub record: OnrampSessionRecord,
    pub created: bool,
}

/// What one webhook delivery did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OnrampWebhookOutcome {
    /// The event was new and moved (or confirmed) the session
    /// state; carries the resulting status.
    Applied(SessionStatus),
    /// The exact bytes were already recorded; nothing changed.
    Duplicate,
    /// No session exists under the partner order id.
    NotFound,
    /// The session is terminal; the event was recorded but
    /// changed nothing.
    Terminal,
}

/// What one observed transfer did to a session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OnrampArrivalOutcome {
    /// The arrival was recorded on this session.
    Recorded(Uuid),
    /// The same arrival was already recorded.
    AlreadyRecorded,
    /// A second, different delivery hit a session that already
    /// has one: the session moved to `needs_review`.
    ConflictNeedsReview(Uuid),
    /// A previously recorded arrival was removed by a reorg.
    Removed(Uuid),
    /// No live session matches this transfer.
    Unmatched,
}

const ONRAMP_COLUMNS: &str = "id, unified_checkout_id, payment_id, project_id, tenant_id, \
    provider, provider_order_id, destination_address, chain_id, token_address, asset, \
    fiat_currency, fiat_amount_minor, expected_crypto_minor, delivered_crypto_minor, \
    provider_claimed_minor, claim_mismatch, fee_bearer, status, arrival_tx_hash, \
    arrival_log_index, arrival_block, arrival_at, arrival_confirmed, settled_unarrived, \
    reorg_after_close, excess_minor, shortfall_minor, widget_url, widget_expires_at, \
    expires_at, created_at, updated_at";

fn onramp_record(row: &sqlx::postgres::PgRow) -> OnrampSessionRecord {
    OnrampSessionRecord {
        id: row.get("id"),
        unified_checkout_id: row.get("unified_checkout_id"),
        payment_id: row.get("payment_id"),
        project_id: row.get("project_id"),
        tenant_id: row.get("tenant_id"),
        provider: row.get("provider"),
        provider_order_id: row.get("provider_order_id"),
        destination_address: row.get("destination_address"),
        chain_id: row.get("chain_id"),
        token_address: row.get("token_address"),
        asset: row.get("asset"),
        fiat_currency: row.get("fiat_currency"),
        fiat_amount_minor: row.get("fiat_amount_minor"),
        expected_crypto_minor: row.get("expected_crypto_minor"),
        delivered_crypto_minor: row.get("delivered_crypto_minor"),
        provider_claimed_minor: row.get("provider_claimed_minor"),
        claim_mismatch: row.get("claim_mismatch"),
        fee_bearer: row.get("fee_bearer"),
        status: row.get("status"),
        arrival_tx_hash: row.get("arrival_tx_hash"),
        arrival_log_index: row.get("arrival_log_index"),
        arrival_block: row.get("arrival_block"),
        arrival_at: row.get("arrival_at"),
        arrival_confirmed: row.get("arrival_confirmed"),
        settled_unarrived: row.get("settled_unarrived"),
        reorg_after_close: row.get("reorg_after_close"),
        excess_minor: row.get("excess_minor"),
        shortfall_minor: row.get("shortfall_minor"),
        widget_url: row.get("widget_url"),
        widget_expires_at: row.get("widget_expires_at"),
        expires_at: row.get("expires_at"),
        created_at: row.get("created_at"),
        updated_at: row.get("updated_at"),
    }
}

const LIVE_STATUSES: [&str; 3] = ["created", "provider_settled", "needs_review"];

impl NodeDb {
    /// Create the session for a checkout, or return the live one
    /// that already exists for it (the partial unique index is
    /// the race backstop; a lost race re-reads the winner).
    pub async fn create_onramp_session(
        &self,
        new: &NewOnrampSession,
    ) -> Result<CreateOnrampOutcome, sqlx::Error> {
        if let Some(existing) = self.live_onramp_session(new.unified_checkout_id).await? {
            return Ok(CreateOnrampOutcome {
                record: existing,
                created: false,
            });
        }
        let id = Uuid::new_v4();
        let inserted = sqlx::query(&format!(
            "INSERT INTO onramp_sessions (
                id, unified_checkout_id, payment_id, project_id, tenant_id, provider,
                destination_address, chain_id, token_address, asset, fiat_currency,
                fiat_amount_minor, expected_crypto_minor, fee_bearer, expires_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15)
             RETURNING {ONRAMP_COLUMNS}"
        ))
        .bind(id)
        .bind(new.unified_checkout_id)
        .bind(new.payment_id)
        .bind(new.project_id)
        .bind(new.tenant_id)
        .bind(&new.provider)
        .bind(&new.destination_address)
        .bind(new.chain_id)
        .bind(&new.token_address)
        .bind(&new.asset)
        .bind(&new.fiat_currency)
        .bind(new.fiat_amount_minor)
        .bind(&new.expected_crypto_minor)
        .bind(&new.fee_bearer)
        .bind(new.expires_at)
        .fetch_optional(&self.pool)
        .await;
        match inserted {
            Ok(Some(row)) => Ok(CreateOnrampOutcome {
                record: onramp_record(&row),
                created: true,
            }),
            // A concurrent create won the unique index: return
            // the winner's row. Any other failure is the error.
            other => {
                if let Some(existing) = self.live_onramp_session(new.unified_checkout_id).await? {
                    return Ok(CreateOnrampOutcome {
                        record: existing,
                        created: false,
                    });
                }
                match other {
                    Ok(_) => Err(sqlx::Error::RowNotFound),
                    Err(err) => Err(err),
                }
            }
        }
    }

    async fn live_onramp_session(
        &self,
        unified_checkout_id: Uuid,
    ) -> Result<Option<OnrampSessionRecord>, sqlx::Error> {
        let row = sqlx::query(&format!(
            "SELECT {ONRAMP_COLUMNS} FROM onramp_sessions
             WHERE unified_checkout_id = $1 AND status = ANY($2)
             ORDER BY created_at ASC LIMIT 1"
        ))
        .bind(unified_checkout_id)
        .bind(&LIVE_STATUSES[..])
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map(|r| onramp_record(&r)))
    }

    pub async fn get_onramp_session(
        &self,
        id: Uuid,
    ) -> Result<Option<OnrampSessionRecord>, sqlx::Error> {
        let row = sqlx::query(&format!(
            "SELECT {ONRAMP_COLUMNS} FROM onramp_sessions WHERE id = $1"
        ))
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map(|r| onramp_record(&r)))
    }

    /// Store the freshly minted widget URL on the session so an
    /// idempotent create can hand the same live URL back.
    pub async fn set_onramp_widget(
        &self,
        id: Uuid,
        widget_url: &str,
        widget_expires_at: OffsetDateTime,
    ) -> Result<(), sqlx::Error> {
        sqlx::query(
            "UPDATE onramp_sessions
             SET widget_url = $2, widget_expires_at = $3, updated_at = now()
             WHERE id = $1",
        )
        .bind(id)
        .bind(widget_url)
        .bind(widget_expires_at)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Apply one provider webhook delivery. Byte-level dedupe
    /// first (the events table's unique hash), then the pure
    /// state machine under the session row's lock. This NEVER
    /// closes a checkout: it records the provider's claim.
    pub async fn apply_onramp_webhook(
        &self,
        partner_order_id: Uuid,
        provider: &str,
        payload_hash: &str,
        order: &ProviderOrder,
        claimed_minor: Option<u128>,
    ) -> Result<OnrampWebhookOutcome, sqlx::Error> {
        let mut tx = self.pool.begin().await?;
        let exists = sqlx::query("SELECT id FROM onramp_sessions WHERE id = $1")
            .bind(partner_order_id)
            .fetch_optional(&mut *tx)
            .await?;
        let event_row = sqlx::query(
            "INSERT INTO onramp_webhook_events (id, provider, payload_hash, session_id)
             VALUES ($1, $2, $3, $4)
             ON CONFLICT (provider, payload_hash) DO NOTHING
             RETURNING id",
        )
        .bind(Uuid::new_v4())
        .bind(provider)
        .bind(payload_hash)
        .bind(exists.as_ref().map(|_| partner_order_id))
        .fetch_optional(&mut *tx)
        .await?;
        if event_row.is_none() {
            tx.commit().await?;
            return Ok(OnrampWebhookOutcome::Duplicate);
        }
        if exists.is_none() {
            tx.commit().await?;
            return Ok(OnrampWebhookOutcome::NotFound);
        }
        let row = sqlx::query(&format!(
            "SELECT {ONRAMP_COLUMNS} FROM onramp_sessions WHERE id = $1 FOR UPDATE"
        ))
        .bind(partner_order_id)
        .fetch_one(&mut *tx)
        .await?;
        let session = onramp_record(&row);
        let current = SessionStatus::parse(&session.status).unwrap_or(SessionStatus::Created);
        let next = match apply_provider_status(current, order.status) {
            Ok(next) => next,
            Err(_) => {
                tx.commit().await?;
                return Ok(OnrampWebhookOutcome::Terminal);
            }
        };
        let claimed_text = claimed_minor.map(|amount| amount.to_string());
        let mismatch = match (&claimed_text, &session.delivered_crypto_minor) {
            (Some(claimed), Some(delivered)) => claimed != delivered,
            _ => session.claim_mismatch,
        };
        sqlx::query(
            "UPDATE onramp_sessions
             SET status = $2,
                 provider_order_id = COALESCE($3, provider_order_id),
                 provider_claimed_minor = COALESCE($4, provider_claimed_minor),
                 claim_mismatch = $5,
                 updated_at = now()
             WHERE id = $1",
        )
        .bind(session.id)
        .bind(next.as_str())
        .bind(if order.provider_order_id.is_empty() {
            None
        } else {
            Some(order.provider_order_id.clone())
        })
        .bind(claimed_text)
        .bind(mismatch)
        .execute(&mut *tx)
        .await?;
        Self::write_audit_tx(
            &mut tx,
            session.tenant_id,
            "checkout.onramp.provider_event",
            serde_json::json!({
                "sessionId": session.id,
                "provider": provider,
                "providerOrderId": order.provider_order_id,
                "providerStatus": format!("{:?}", order.status),
                "sessionStatus": next.as_str(),
            }),
        )
        .await?;
        tx.commit().await?;
        Ok(OnrampWebhookOutcome::Applied(next))
    }

    /// Distinct destination addresses of live sessions on one
    /// chain, for the watcher's watched-address set.
    pub async fn list_onramp_watched_addresses(
        &self,
        chain_id: i64,
    ) -> Result<Vec<String>, sqlx::Error> {
        let rows = sqlx::query(
            "SELECT DISTINCT destination_address FROM onramp_sessions
             WHERE chain_id = $1 AND status IN ('created', 'provider_settled')",
        )
        .bind(chain_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.iter().map(|r| r.get("destination_address")).collect())
    }

    /// Record one watcher-observed transfer against the oldest
    /// matching live session. Mirrors `apply_deposit_event`'s
    /// contract: a transfer that matches nothing is a clean
    /// no-op (`Unmatched`), never an error.
    #[allow(clippy::too_many_arguments)]
    pub async fn record_onramp_arrival(
        &self,
        chain_id: i64,
        to_address: &str,
        token_address: &str,
        amount: u128,
        tx_hash: &str,
        log_index: i64,
        block_number: i64,
        removed: bool,
    ) -> Result<OnrampArrivalOutcome, sqlx::Error> {
        let mut tx = self.pool.begin().await?;
        let row = sqlx::query(&format!(
            "SELECT {ONRAMP_COLUMNS} FROM onramp_sessions
             WHERE chain_id = $1
               AND lower(destination_address) = lower($2)
               AND lower(token_address) = lower($3)
               AND status IN ('created', 'provider_settled', 'closed', 'needs_review')
             ORDER BY created_at ASC LIMIT 1
             FOR UPDATE"
        ))
        .bind(chain_id)
        .bind(to_address)
        .bind(token_address)
        .fetch_optional(&mut *tx)
        .await?;
        let Some(row) = row else {
            tx.commit().await?;
            return Ok(OnrampArrivalOutcome::Unmatched);
        };
        let session = onramp_record(&row);
        let same_arrival = session.arrival_tx_hash.as_deref() == Some(tx_hash)
            && session.arrival_log_index == Some(log_index);
        if removed {
            if !same_arrival {
                tx.commit().await?;
                return Ok(OnrampArrivalOutcome::Unmatched);
            }
            if session.status == SessionStatus::Closed.as_str() {
                // The arrival that closed this checkout is gone:
                // the checkout stays closed (its webhook already
                // fired), but the session goes to review with the
                // reorg flag set — the operator's signal to act.
                sqlx::query(
                    "UPDATE onramp_sessions
                     SET status = 'needs_review', reorg_after_close = true,
                         arrival_confirmed = false, updated_at = now()
                     WHERE id = $1",
                )
                .bind(session.id)
                .execute(&mut *tx)
                .await?;
            } else {
                sqlx::query(
                    "UPDATE onramp_sessions
                     SET arrival_tx_hash = NULL, arrival_log_index = NULL,
                         arrival_block = NULL, arrival_at = NULL,
                         delivered_crypto_minor = NULL, arrival_confirmed = false,
                         updated_at = now()
                     WHERE id = $1",
                )
                .bind(session.id)
                .execute(&mut *tx)
                .await?;
            }
            Self::write_audit_tx(
                &mut tx,
                session.tenant_id,
                "checkout.onramp.arrival_removed",
                serde_json::json!({
                    "sessionId": session.id,
                    "txHash": tx_hash,
                    "logIndex": log_index,
                }),
            )
            .await?;
            tx.commit().await?;
            return Ok(OnrampArrivalOutcome::Removed(session.id));
        }
        if session.arrival_tx_hash.is_some() {
            if same_arrival {
                tx.commit().await?;
                return Ok(OnrampArrivalOutcome::AlreadyRecorded);
            }
            // A second, different delivery to the same session:
            // record nothing over the first arrival; a human
            // reconciles the double delivery.
            sqlx::query(
                "UPDATE onramp_sessions SET status = 'needs_review', updated_at = now()
                 WHERE id = $1 AND status <> 'needs_review'",
            )
            .bind(session.id)
            .execute(&mut *tx)
            .await?;
            Self::write_audit_tx(
                &mut tx,
                session.tenant_id,
                "checkout.onramp.double_delivery",
                serde_json::json!({
                    "sessionId": session.id,
                    "firstTxHash": session.arrival_tx_hash,
                    "secondTxHash": tx_hash,
                    "secondAmountMinor": amount.to_string(),
                }),
            )
            .await?;
            tx.commit().await?;
            return Ok(OnrampArrivalOutcome::ConflictNeedsReview(session.id));
        }
        sqlx::query(
            "UPDATE onramp_sessions
             SET delivered_crypto_minor = $2, arrival_tx_hash = $3,
                 arrival_log_index = $4, arrival_block = $5, arrival_at = now(),
                 claim_mismatch = CASE
                     WHEN provider_claimed_minor IS NOT NULL
                     THEN provider_claimed_minor <> $2
                     ELSE claim_mismatch END,
                 updated_at = now()
             WHERE id = $1",
        )
        .bind(session.id)
        .bind(amount.to_string())
        .bind(tx_hash)
        .bind(log_index)
        .bind(block_number)
        .execute(&mut *tx)
        .await?;
        Self::write_audit_tx(
            &mut tx,
            session.tenant_id,
            "checkout.onramp.arrival_detected",
            serde_json::json!({
                "sessionId": session.id,
                "txHash": tx_hash,
                "logIndex": log_index,
                "blockNumber": block_number,
                "amountMinor": amount.to_string(),
            }),
        )
        .await?;
        tx.commit().await?;
        Ok(OnrampArrivalOutcome::Recorded(session.id))
    }

    /// Confirm arrivals at depth and settle their sessions:
    /// classify the delivered amount with the existing policy
    /// and close exact/overpaid checkouts through the existing
    /// exactly-once close. Underpaid, late and double-closed
    /// outcomes land in `needs_review` with the figures stored.
    /// Returns the session ids this call closed.
    pub async fn reconcile_onramp_arrivals(
        &self,
        chain_id: i64,
        latest_block: i64,
        confirmations: i64,
    ) -> Result<Vec<Uuid>, sqlx::Error> {
        let rows = sqlx::query(&format!(
            "SELECT {ONRAMP_COLUMNS} FROM onramp_sessions
             WHERE chain_id = $1
               AND arrival_tx_hash IS NOT NULL
               AND arrival_confirmed = false
               AND status IN ('created', 'provider_settled')
               AND arrival_block + $3 <= $2
             ORDER BY created_at ASC"
        ))
        .bind(chain_id)
        .bind(latest_block)
        .bind(confirmations)
        .fetch_all(&self.pool)
        .await?;
        let mut closed = Vec::new();
        for row in &rows {
            let session = onramp_record(row);
            if self.settle_onramp_session(&session).await? {
                closed.push(session.id);
            }
        }
        Ok(closed)
    }

    /// Settle one confirmed-arrival session. Returns true when
    /// this call closed the checkout.
    async fn settle_onramp_session(
        &self,
        session: &OnrampSessionRecord,
    ) -> Result<bool, sqlx::Error> {
        let expected: u128 = session.expected_crypto_minor.parse().unwrap_or(0);
        let delivered: u128 = session
            .delivered_crypto_minor
            .as_deref()
            .unwrap_or("0")
            .parse()
            .unwrap_or(0);
        let classification = match (
            i64::try_from(expected),
            i64::try_from(delivered),
            session.arrival_at,
        ) {
            (Ok(gross), Ok(paid), Some(arrival_at)) => classify_payment(
                gross,
                paid,
                session.expires_at.unix_timestamp(),
                arrival_at.unix_timestamp(),
            )
            .ok(),
            _ => None,
        };
        match classification {
            Some(
                PaymentClassification::Exact { .. } | PaymentClassification::Overpaid { .. },
            ) => {
                let excess = delivered.saturating_sub(expected);
                sqlx::query(
                    "UPDATE onramp_sessions
                     SET arrival_confirmed = true,
                         excess_minor = $2, updated_at = now()
                     WHERE id = $1",
                )
                .bind(session.id)
                .bind(if excess > 0 {
                    Some(excess.to_string())
                } else {
                    None
                })
                .execute(&self.pool)
                .await?;
                match self
                    .close_unified_checkout(
                        session.unified_checkout_id,
                        "card_onramp",
                        "onramp-watcher",
                    )
                    .await?
                {
                    super::UnifiedCloseOutcome::Closed(_) => {
                        sqlx::query(
                            "UPDATE onramp_sessions SET status = 'closed', updated_at = now()
                             WHERE id = $1",
                        )
                        .bind(session.id)
                        .execute(&self.pool)
                        .await?;
                        Ok(true)
                    }
                    // Another rail closed first: this delivery is
                    // a double payment, recorded by the close
                    // path itself; the session goes to review.
                    super::UnifiedCloseOutcome::Duplicate { .. }
                    | super::UnifiedCloseOutcome::NotFound => {
                        sqlx::query(
                            "UPDATE onramp_sessions SET status = 'needs_review', updated_at = now()
                             WHERE id = $1",
                        )
                        .bind(session.id)
                        .execute(&self.pool)
                        .await?;
                        Ok(false)
                    }
                }
            }
            Some(PaymentClassification::Underpaid {
                shortfall_minor, ..
            }) => {
                sqlx::query(
                    "UPDATE onramp_sessions
                     SET arrival_confirmed = true, status = 'needs_review',
                         shortfall_minor = $2, updated_at = now()
                     WHERE id = $1",
                )
                .bind(session.id)
                .bind(shortfall_minor.to_string())
                .execute(&self.pool)
                .await?;
                Ok(false)
            }
            // Late arrival (after the session window) and every
            // unclassifiable shape: the money is real and on
            // chain, so it is recorded and reviewed, never
            // silently dropped or silently accepted.
            Some(PaymentClassification::ExpiredPayment { .. }) | None => {
                sqlx::query(
                    "UPDATE onramp_sessions
                     SET arrival_confirmed = true, status = 'needs_review',
                         updated_at = now()
                     WHERE id = $1",
                )
                .bind(session.id)
                .execute(&self.pool)
                .await?;
                Ok(false)
            }
        }
    }

    /// Lapse sessions whose window ended with no arrival at
    /// all. A session the provider claimed settled is flagged
    /// `settled_unarrived` — the claim/delivery gap an operator
    /// chases with the provider.
    pub async fn expire_onramp_sessions(&self) -> Result<u64, sqlx::Error> {
        let result = sqlx::query(
            "UPDATE onramp_sessions
             SET settled_unarrived = (status = 'provider_settled'),
                 status = 'expired', updated_at = now()
             WHERE status IN ('created', 'provider_settled')
               AND expires_at < now()
               AND arrival_tx_hash IS NULL",
        )
        .execute(&self.pool)
        .await?;
        Ok(result.rows_affected())
    }
}
