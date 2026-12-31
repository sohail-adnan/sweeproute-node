//! Ledger idempotency and transactional audit (split from db.rs for the
//! C16 line-cap ratchet; behaviour unchanged by the move).

use sqlx::Row;
use uuid::Uuid;

use super::{NodeDb, SweepBatchFeeItem};

pub(super) const RECORD_DEPOSIT_EVENT_SQL: &str = "INSERT INTO deposit_events
    (id, payment_id, chain_id, tx_hash, log_index, block_number, amount, removed)
    VALUES ($1,$2,$3,$4,$5,$6,$7,$8)
    ON CONFLICT (chain_id, tx_hash, log_index) DO UPDATE SET
        block_number = EXCLUDED.block_number,
        removed = EXCLUDED.removed
    WHERE deposit_events.payment_id = EXCLUDED.payment_id
      AND deposit_events.amount = EXCLUDED.amount
      AND (deposit_events.block_number IS DISTINCT FROM EXCLUDED.block_number
           OR deposit_events.removed IS DISTINCT FROM EXCLUDED.removed)
    RETURNING id";

pub(super) const RECONCILE_CONFIRMATIONS_SQL: &str =
    "SELECT p.id, p.project_id, pr.tenant_id, p.received_amount,
        p.token_address, p.token_decimals, d.order_id,
        (SELECT MAX(e.block_number) FROM deposit_events e
         WHERE e.payment_id = p.id AND NOT e.removed) AS max_block
    FROM payments p
    JOIN projects pr ON pr.id = p.project_id
    JOIN deposit_addresses d ON d.id = p.deposit_address_id
    WHERE p.chain_id = $1 AND p.status = 'confirming'
      AND EXISTS (SELECT 1 FROM deposit_events e
                  WHERE e.payment_id = p.id AND NOT e.removed)
    ORDER BY p.id
    FOR UPDATE OF p";

pub(super) const CLAIM_DUE_SWEEP_PAYMENTS_SQL: &str =
    "SELECT p.id AS payment_id, p.project_id, p.deposit_address_id, p.chain_id, p.token_address,
        p.received_amount, d.recipient_address, d.operator_collector, d.order_id_bytes32,
        d.expected_decimals, d.flat_fee_usd_micros, d.platform_fee_bps, d.operator_fee_bps,
        d.min_gross_amount,
        COALESCE(s.min_sweep_amount, '0') AS min_sweep_amount,
        COALESCE(s.max_sweep_wait_secs, 21600) AS max_sweep_wait_secs,
        s.last_swept_at
    FROM payments p
    JOIN deposit_addresses d ON d.id = p.deposit_address_id
    JOIN projects pr ON pr.id = p.project_id
    LEFT JOIN sweep_settings s
      ON s.project_id = p.project_id
     AND s.chain_id = p.chain_id
     AND lower(s.token_address) = lower(p.token_address)
    WHERE p.chain_id = $1
      AND (d.factory_address IS NULL OR lower(d.factory_address) = lower($4))
      AND p.status = 'complete'
      AND p.sweep_batch_id IS NULL
      AND pr.tenant_id = $2
      AND (CASE WHEN p.received_amount ~ '^[0-9]+$'
                THEN p.received_amount::numeric ELSE 0 END) > 0
      AND ($3
        OR ((CASE WHEN COALESCE(s.min_sweep_amount, '0') ~ '^[0-9]+$'
                  THEN COALESCE(s.min_sweep_amount, '0')::numeric ELSE 0 END) > 0
            AND (CASE WHEN p.received_amount ~ '^[0-9]+$'
                      THEN p.received_amount::numeric ELSE 0 END)
                >= (CASE WHEN COALESCE(s.min_sweep_amount, '0') ~ '^[0-9]+$'
                         THEN COALESCE(s.min_sweep_amount, '0')::numeric ELSE 0 END))
        OR s.last_swept_at IS NULL
        OR EXTRACT(EPOCH FROM (now() - s.last_swept_at))
           >= COALESCE(s.max_sweep_wait_secs, 21600))
    ORDER BY p.created_at ASC
    LIMIT 50
    FOR UPDATE OF p SKIP LOCKED";

pub(super) const WRITE_AUDIT_TX_SQL: &str =
    "INSERT INTO audit_logs (tenant_id, action, details) VALUES ($1,$2,$3)";

pub(super) const WRITE_AUDIT_DETACHED_SQL: &str =
    "INSERT INTO audit_logs (tenant_id, user_id, action, details) VALUES (NULL,$1,$2,$3)";

/// Signed payment webhook payload (SR-PAY-05): exact amount, coin
/// and network travel in the payload so the merchant plugin can
/// check all three before completing an order.
#[allow(clippy::too_many_arguments)]
pub(super) fn payment_webhook_payload(
    event: &str,
    payment_id: Uuid,
    order_id: &str,
    chain_id: i64,
    token_address: &str,
    token_decimals: i16,
    received_amount: &str,
    confirmations: i64,
) -> serde_json::Value {
    serde_json::json!({
        "event": event,
        "paymentId": payment_id,
        "orderId": order_id,
        "chainId": chain_id,
        "tokenAddress": token_address,
        "tokenDecimals": token_decimals,
        "receivedAmount": received_amount,
        "confirmations": confirmations
    })
}

pub(super) fn canonical_tx_hash(tx_hash: &str) -> String {
    tx_hash.trim().to_ascii_lowercase()
}

pub(super) fn is_reorg_downgrade(previous_status: &str, next_status: &str) -> bool {
    previous_status == "complete" && next_status != "complete"
}

impl NodeDb {
    /// Fee items of one batch, for the platform-fee accrual
    /// recorded when the batch confirms (C46): each item's
    /// gross amount as swept, joined to the fee terms stored
    /// on its deposit row — the exact inputs the batch's
    /// calldata was built from, so the recomputed split is
    /// the split the factory executed. Lives here rather
    /// than with the batch lifecycle because the accrual
    /// caller is compiled without the `sweeper` feature.
    pub async fn list_sweep_batch_fee_items(
        &self,
        batch_id: Uuid,
    ) -> Result<Vec<SweepBatchFeeItem>, sqlx::Error> {
        let rows = sqlx::query(
            "SELECT p.id AS payment_id, p.project_id, p.chain_id, i.gross_amount,
                    d.expected_decimals, d.flat_fee_usd_micros,
                    d.platform_fee_bps, d.operator_fee_bps, d.operator_collector
             FROM sweep_items i
             JOIN payments p ON p.id = i.payment_id
             JOIN deposit_addresses d ON d.id = p.deposit_address_id
             WHERE i.batch_id = $1 ORDER BY p.id",
        )
        .bind(batch_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|r| SweepBatchFeeItem {
                payment_id: r.get("payment_id"),
                project_id: r.get("project_id"),
                chain_id: r.get("chain_id"),
                gross_amount: r.get("gross_amount"),
                expected_decimals: r.get("expected_decimals"),
                flat_fee_usd_micros: r.get("flat_fee_usd_micros"),
                platform_fee_bps: r.get("platform_fee_bps"),
                operator_fee_bps: r.get("operator_fee_bps"),
                operator_collector: r.get("operator_collector"),
            })
            .collect())
    }

    /// Settled volume in the last 7 days, in USD micros, for signed
    /// fee-tier resolution. Complete payments only; received token
    /// units are scaled by token decimals (stablecoin = USD).
    pub async fn weekly_settled_volume_usd_micros(&self) -> Result<u64, sqlx::Error> {
        let row = sqlx::query(
            "SELECT COALESCE(SUM(received_amount::numeric * \
             power(10::numeric, 6 - token_decimals)), 0)::bigint AS volume \
             FROM payments \
             WHERE status = 'complete' \
               AND created_at >= now() - interval '7 days'",
        )
        .fetch_one(&self.pool)
        .await?;
        let volume: i64 = row.get("volume");
        Ok(u64::try_from(volume).unwrap_or(0))
    }

    pub async fn write_audit(
        &self,
        tenant_id: Uuid,
        user_id: Option<Uuid>,
        action: &str,
        details: serde_json::Value,
    ) -> Result<(), sqlx::Error> {
        sqlx::query(
            "INSERT INTO audit_logs (tenant_id, user_id, action, details) VALUES ($1,$2,$3,$4)",
        )
        .bind(tenant_id)
        .bind(user_id)
        .bind(action)
        .bind(details)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Audit row with no tenant (OWASP LOW-7, 2026-12-29): a
    /// failed login for an unknown email has no tenant or user
    /// to attach, but the attempt must still be recorded. The
    /// row's `created_at` is the attempt time.
    pub async fn write_audit_detached(
        &self,
        user_id: Option<Uuid>,
        action: &str,
        details: serde_json::Value,
    ) -> Result<(), sqlx::Error> {
        sqlx::query(WRITE_AUDIT_DETACHED_SQL)
            .bind(user_id)
            .bind(action)
            .bind(details)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub(super) async fn write_audit_tx(
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        tenant_id: Uuid,
        action: &str,
        details: serde_json::Value,
    ) -> Result<(), sqlx::Error> {
        sqlx::query(WRITE_AUDIT_TX_SQL)
            .bind(tenant_id)
            .bind(action)
            .bind(details)
            .execute(&mut **tx)
            .await?;
        Ok(())
    }

    pub(crate) async fn write_audit_with_user_tx(
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        tenant_id: Uuid,
        user_id: Option<Uuid>,
        action: &str,
        details: serde_json::Value,
    ) -> Result<(), sqlx::Error> {
        sqlx::query(
            "INSERT INTO audit_logs (tenant_id, user_id, action, details) VALUES ($1,$2,$3,$4)",
        )
        .bind(tenant_id)
        .bind(user_id)
        .bind(action)
        .bind(details)
        .execute(&mut **tx)
        .await?;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn expire_stale_payments(&self) -> Result<u64, sqlx::Error> {
        let mut tx = self.pool.begin().await?;
        let rows = sqlx::query(
            "WITH due AS (
                 SELECT id, status FROM payments
                 WHERE status IN ('pending', 'scanning') AND expires_at < now()
                 FOR UPDATE
             )
             UPDATE payments p SET status = 'expired', updated_at = now()
             FROM due, projects pr, deposit_addresses d
             WHERE p.id = due.id AND pr.id = p.project_id AND d.id = p.deposit_address_id
             RETURNING p.id, p.project_id, pr.tenant_id, due.status AS previous_status,
                       p.chain_id, p.token_address, p.token_decimals,
                       p.received_amount, p.confirmations, d.order_id",
        )
        .fetch_all(&mut *tx)
        .await?;
        for r in &rows {
            let pid: Uuid = r.get("id");
            let proj: Uuid = r.get("project_id");
            let tenant_id: Uuid = r.get("tenant_id");
            let previous_status: String = r.get("previous_status");
            let mut payload = payment_webhook_payload(
                "payment.expired",
                pid,
                &r.get::<String, _>("order_id"),
                r.get("chain_id"),
                &r.get::<String, _>("token_address"),
                r.get("token_decimals"),
                &r.get::<String, _>("received_amount"),
                i64::from(r.get::<i32, _>("confirmations")),
            );
            payload["previousStatus"] = serde_json::json!(previous_status);
            sqlx::query("INSERT INTO webhook_deliveries (id, project_id, event_type, payload) VALUES ($1,$2,'payment.expired',$3)")
                .bind(Uuid::new_v4())
                .bind(proj)
                .bind(payload)
                .execute(&mut *tx)
                .await?;
            Self::write_audit_tx(
                &mut tx,
                tenant_id,
                "payment.status_changed",
                serde_json::json!({
                    "paymentId": pid,
                    "previousStatus": previous_status,
                    "status": "expired"
                }),
            )
            .await?;
        }
        tx.commit().await?;
        Ok(rows.len() as u64)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn apply_deposit_event(
        &self,
        chain_id: i64,
        to_address: &str,
        token_address: &str,
        amount: u128,
        tx_hash: &str,
        log_index: i32,
        block_number: i64,
        removed: bool,
        latest_block: i64,
        required_confirmations: u64,
    ) -> Result<(), sqlx::Error> {
        let normalized_tx_hash = canonical_tx_hash(tx_hash);
        let mut tx = self.pool.begin().await?;
        let prow = sqlx::query(
            "SELECT p.id, p.project_id, pr.tenant_id, p.expected_amount, p.status,
                    p.token_address, p.token_decimals, d.order_id
             FROM payments p
             JOIN deposit_addresses d ON d.id = p.deposit_address_id
             JOIN projects pr ON pr.id = p.project_id
             WHERE p.chain_id = $1
               AND lower(d.deposit_address) = lower($2)
               AND lower(p.token_address) = lower($3)
               AND p.sweep_batch_id IS NULL
             ORDER BY p.created_at DESC LIMIT 1
             FOR UPDATE",
        )
        .bind(chain_id)
        .bind(to_address)
        .bind(token_address)
        .fetch_optional(&mut *tx)
        .await?;

        let Some(r) = prow else {
            tx.commit().await?;
            return Ok(());
        };

        let payment_id: Uuid = r.get("id");
        let project_id: Uuid = r.get("project_id");
        let tenant_id: Uuid = r.get("tenant_id");
        let expected: u128 = r.get::<String, _>("expected_amount").parse().unwrap_or(0);
        let prev_status: String = r.get("status");
        let token_address: String = r.get("token_address");
        let token_decimals: i16 = r.get("token_decimals");
        let order_id: String = r.get("order_id");

        let event_write = sqlx::query(RECORD_DEPOSIT_EVENT_SQL)
            .bind(Uuid::new_v4())
            .bind(payment_id)
            .bind(chain_id)
            .bind(&normalized_tx_hash)
            .bind(log_index)
            .bind(block_number)
            .bind(amount.to_string())
            .bind(removed)
            .fetch_optional(&mut *tx)
            .await?;
        if event_write.is_none() {
            let existing = sqlx::query(
                "SELECT payment_id, amount FROM deposit_events
                 WHERE chain_id = $1 AND tx_hash = $2 AND log_index = $3",
            )
            .bind(chain_id)
            .bind(&normalized_tx_hash)
            .bind(log_index)
            .fetch_optional(&mut *tx)
            .await?;
            let Some(existing) = existing else {
                tx.rollback().await?;
                return Err(sqlx::Error::Protocol(
                    "deposit event conflict disappeared during recording".to_string(),
                ));
            };
            let existing_payment: Uuid = existing.get("payment_id");
            let existing_amount: String = existing.get("amount");
            if existing_payment != payment_id || existing_amount != amount.to_string() {
                tx.rollback().await?;
                return Err(sqlx::Error::Protocol(
                    "deposit event key conflicts with a different payment or amount".to_string(),
                ));
            }
        } else {
            Self::write_audit_tx(
                &mut tx,
                tenant_id,
                if removed {
                    "payment.deposit_event_removed"
                } else {
                    "payment.deposit_event_recorded"
                },
                serde_json::json!({
                    "paymentId": payment_id,
                    "orderId": order_id.clone(),
                    "chainId": chain_id,
                    "txHash": normalized_tx_hash,
                    "logIndex": log_index,
                    "blockNumber": block_number,
                    "amount": amount.to_string(),
                    "removed": removed
                }),
            )
            .await?;
        }

        // Recompute exact received sum & oldest/newest block from active (non-removed) events.
        let evs = sqlx::query(
            "SELECT amount, block_number FROM deposit_events WHERE payment_id = $1 AND NOT removed",
        )
        .bind(payment_id)
        .fetch_all(&mut *tx)
        .await?;

        let mut total: u128 = 0;
        let mut max_block: i64 = 0;
        for ev in &evs {
            total = total.saturating_add(ev.get::<String, _>("amount").parse().unwrap_or(0));
            let b: i64 = ev.get("block_number");
            if b > max_block {
                max_block = b;
            }
        }
        let confs: u64 = if max_block > 0 && latest_block >= max_block {
            (latest_block - max_block + 1) as u64
        } else {
            0
        };
        let next_status = next_payment_status(total, expected, confs, required_confirmations);

        sqlx::query(
            "UPDATE payments
             SET received_amount = $2, status = $3, confirmations = $4, tx_hash = $5, log_index = $6, updated_at = now()
             WHERE id = $1",
        )
        .bind(payment_id)
        .bind(total.to_string())
        .bind(next_status)
        // Confirmations count is bounded and safe to cast to i32 for DB storage
        .bind(i32::try_from(confs).unwrap_or(i32::MAX))
        .bind(&normalized_tx_hash)
        .bind(log_index)
        .execute(&mut *tx)
        .await?;

        if next_status != prev_status {
            let ev_type = format!("payment.{next_status}");
            let reorged = is_reorg_downgrade(&prev_status, next_status);
            Self::write_audit_tx(
                &mut tx,
                tenant_id,
                "payment.status_changed",
                serde_json::json!({
                    "paymentId": payment_id,
                    "orderId": order_id.clone(),
                    "previousStatus": prev_status,
                    "status": next_status,
                    "chainId": chain_id,
                    "txHash": normalized_tx_hash,
                    "receivedAmount": total.to_string(),
                    "confirmations": confs,
                    "reorged": reorged
                }),
            )
            .await?;
            sqlx::query("INSERT INTO webhook_deliveries (id, project_id, event_type, payload) VALUES ($1,$2,$3,$4)")
                .bind(Uuid::new_v4())
                .bind(project_id)
                .bind(&ev_type)
                .bind({
                    let mut payload = payment_webhook_payload(
                        &ev_type,
                        payment_id,
                        &order_id,
                        chain_id,
                        &token_address,
                        token_decimals,
                        &total.to_string(),
                        confs as i64,
                    );
                    payload["txHash"] = serde_json::json!(normalized_tx_hash);
                    payload["previousStatus"] = serde_json::json!(prev_status);
                    payload["reorged"] = serde_json::json!(reorged);
                    payload
                })
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        Ok(())
    }
}

/// Payment status from received amount and confirmations. Ledger
/// logic (shared database layer), not watcher code.
pub(crate) fn next_payment_status(
    received: u128,
    expected: u128,
    confirmations: u64,
    required_confirmations: u64,
) -> &'static str {
    if received == 0 {
        "pending"
    } else if received < expected {
        "scanning"
    } else if confirmations < required_confirmations {
        "confirming"
    } else {
        "complete"
    }
}
