//! Sweep batch lifecycle (split from `db.rs` for the C16 line-cap
//! ratchet and the C28 modular rework; behaviour unchanged by the move).

use sqlx::Row;
use uuid::Uuid;

use time::OffsetDateTime;

use super::ledger::{canonical_tx_hash, CLAIM_DUE_SWEEP_PAYMENTS_SQL};
use super::{NodeDb, SweepBatchRecord, SweepCandidate, SweepDepositRow, SweepSettingRecord};

fn sweep_batch_record(r: &sqlx::postgres::PgRow) -> SweepBatchRecord {
    SweepBatchRecord {
        id: r.get("id"),
        tenant_id: r.get("tenant_id"),
        chain_id: r.get("chain_id"),
        status: r.get("status"),
        factory_address: r.get("factory_address"),
        calldata: r.get("calldata"),
        total_gross: r.get("total_gross"),
        trigger_mode: r.get("trigger_mode"),
        tx_hash: r.get("tx_hash"),
        item_count: r.get("item_count"),
        confirmed_at: r.get("confirmed_at"),
        created_at: r.get("created_at"),
    }
}

impl NodeDb {
    pub async fn queue_due_sweep_batch(
        &self,
        chain_id: i64,
        factory_address: &str,
        tenant_id: Uuid,
        manual: bool,
    ) -> Result<Option<SweepBatchRecord>, sqlx::Error> {
        let mut tx = self.pool.begin().await?;
        let rows = sqlx::query(CLAIM_DUE_SWEEP_PAYMENTS_SQL)
            .bind(chain_id)
            .bind(tenant_id)
            .bind(manual)
            .fetch_all(&mut *tx)
            .await?;

        let now = OffsetDateTime::now_utc();
        let mut candidates = Vec::new();
        for r in &rows {
            let recv_str: String = r.get("received_amount");
            let recv: u128 = recv_str.parse().unwrap_or(0);
            let min_amt: u128 = r.get::<String, _>("min_sweep_amount").parse().unwrap_or(0);
            let max_wait: i32 = r.get("max_sweep_wait_secs");
            let last_swept: Option<OffsetDateTime> = r.get("last_swept_at");
            if crate::sweeper::should_trigger_sweep(
                recv,
                min_amt,
                i64::from(max_wait),
                last_swept,
                now,
                manual,
            ) {
                candidates.push(SweepCandidate {
                    payment_id: r.get("payment_id"),
                    deposit_address_id: r.get("deposit_address_id"),
                    chain_id: r.get("chain_id"),
                    token_address: r.get("token_address"),
                    expected_decimals: r.get("expected_decimals"),
                    flat_fee_usd_micros: r.get("flat_fee_usd_micros"),
                    platform_fee_bps: r.get("platform_fee_bps"),
                    operator_fee_bps: r.get("operator_fee_bps"),
                    min_gross_amount: r.get("min_gross_amount"),
                    recipient_address: r.get("recipient_address"),
                    operator_collector: r.get("operator_collector"),
                    order_id_bytes32: r.get("order_id_bytes32"),
                    received_amount: recv_str,
                });
            }
        }

        if candidates.is_empty() {
            tx.commit().await?;
            return Ok(None);
        }

        let Ok((calldata, total_gross)) =
            crate::sweeper::build_calldata_from_candidates(&candidates)
        else {
            tx.commit().await?;
            return Ok(None);
        };

        let batch_id = Uuid::new_v4();
        let trigger_mode = if manual { "manual" } else { "auto" };
        let item_count = candidates.len() as i32;

        let brow = sqlx::query(
            "INSERT INTO sweep_batches (id, tenant_id, chain_id, status, factory_address, calldata, total_gross, trigger_mode, item_count, idempotency_key)
             VALUES ($1,$2,$3,'queued',$4,$5,$6,$7,$8,$9)
             RETURNING created_at",
        )
        .bind(batch_id)
        .bind(tenant_id)
        .bind(chain_id)
        .bind(factory_address)
        .bind(&calldata)
        .bind(total_gross.to_string())
        .bind(trigger_mode)
        .bind(item_count)
        .bind(batch_id.to_string())
        .fetch_one(&mut *tx)
        .await?;

        for c in &candidates {
            sqlx::query(
                "INSERT INTO sweep_items (id, batch_id, payment_id, deposit_address_id, chain_id, token_address, gross_amount)
                 VALUES ($1,$2,$3,$4,$5,$6,$7)",
            )
            .bind(Uuid::new_v4())
            .bind(batch_id)
            .bind(c.payment_id)
            .bind(c.deposit_address_id)
            .bind(c.chain_id)
            .bind(&c.token_address)
            .bind(&c.received_amount)
            .execute(&mut *tx)
            .await?;

            sqlx::query(
                "UPDATE payments SET sweep_batch_id = $2, updated_at = now() WHERE id = $1",
            )
            .bind(c.payment_id)
            .bind(batch_id)
            .execute(&mut *tx)
            .await?;
        }

        Self::write_audit_tx(
            &mut tx,
            tenant_id,
            "sweep.claimed",
            serde_json::json!({
                "batchId": batch_id,
                "chainId": chain_id,
                "paymentIds": candidates.iter().map(|c| c.payment_id).collect::<Vec<_>>(),
                "itemCount": item_count,
                "triggerMode": trigger_mode
            }),
        )
        .await?;

        tx.commit().await?;
        Ok(Some(SweepBatchRecord {
            id: batch_id,
            tenant_id: Some(tenant_id),
            chain_id,
            status: "queued".to_string(),
            factory_address: Some(factory_address.to_string()),
            calldata: Some(calldata),
            total_gross: total_gross.to_string(),
            trigger_mode: trigger_mode.to_string(),
            tx_hash: None,
            item_count,
            confirmed_at: None,
            created_at: brow.get("created_at"),
        }))
    }

    pub async fn list_sweep_batches(
        &self,
        tenant_id: Uuid,
        limit: i64,
    ) -> Result<Vec<SweepBatchRecord>, sqlx::Error> {
        let rows = sqlx::query(
            "SELECT id, tenant_id, chain_id, status, factory_address, calldata, total_gross,
                    trigger_mode, tx_hash, item_count, confirmed_at, created_at
             FROM sweep_batches WHERE tenant_id = $1 ORDER BY created_at DESC LIMIT $2",
        )
        .bind(tenant_id)
        .bind(limit.clamp(1, 100))
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().map(|r| sweep_batch_record(&r)).collect())
    }

    /// Enqueues exactly one deduped webhook delivery per project in a sweep
    /// batch, inside the caller's transaction, so the event exists if and
    /// only if the batch transition commits. `dedupe_suffix` distinguishes
    /// repeatable transitions (e.g. resubmission with a new tx hash).
    async fn enqueue_sweep_webhooks(
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        batch_id: Uuid,
        event_type: &str,
        payload: serde_json::Value,
        dedupe_suffix: &str,
    ) -> Result<(), sqlx::Error> {
        sqlx::query(
            "INSERT INTO webhook_deliveries (id, project_id, event_type, payload, dedupe_key)
             SELECT gen_random_uuid(), sp.project_id, $2,
                    $3::jsonb || jsonb_build_object('projectId', sp.project_id),
                    $2 || ':' || $1::text || ':' || sp.project_id::text || ':' || $4
             FROM (SELECT DISTINCT p.project_id
                   FROM sweep_items i JOIN payments p ON p.id = i.payment_id
                   WHERE i.batch_id = $1) sp
             ON CONFLICT (dedupe_key) WHERE dedupe_key IS NOT NULL DO NOTHING",
        )
        .bind(batch_id)
        .bind(event_type)
        .bind(payload)
        .bind(dedupe_suffix)
        .execute(&mut **tx)
        .await?;
        Ok(())
    }

    pub async fn mark_batch_submitted(
        &self,
        tenant_id: Uuid,
        batch_id: Uuid,
        tx_hash: &str,
    ) -> Result<bool, sqlx::Error> {
        let mut tx = self.pool.begin().await?;
        let current = sqlx::query(
            "SELECT status, tx_hash FROM sweep_batches WHERE id = $1 AND tenant_id = $2 FOR UPDATE",
        )
        .bind(batch_id)
        .bind(tenant_id)
        .fetch_optional(&mut *tx)
        .await?;
        let Some(current) = current else {
            tx.rollback().await?;
            return Ok(false);
        };
        let current_status: String = current.get("status");
        let current_hash: Option<String> = current.get("tx_hash");
        let clean_hash = canonical_tx_hash(tx_hash);
        if current_status == "submitted"
            && current_hash
                .as_deref()
                .is_some_and(|stored| stored.eq_ignore_ascii_case(&clean_hash))
        {
            tx.commit().await?;
            return Ok(true);
        }
        if current_status != "queued" {
            tx.rollback().await?;
            return Ok(false);
        }
        let res = sqlx::query(
            "UPDATE sweep_batches SET status = 'submitted', tx_hash = $3, updated_at = now()
             WHERE id = $1 AND tenant_id = $2 AND status = 'queued'",
        )
        .bind(batch_id)
        .bind(tenant_id)
        .bind(&clean_hash)
        .execute(&mut *tx)
        .await?;
        if res.rows_affected() == 0 {
            tx.rollback().await?;
            return Ok(false);
        }
        Self::write_audit_tx(
            &mut tx,
            tenant_id,
            "sweep.submitted",
            serde_json::json!({ "batchId": batch_id, "txHash": clean_hash }),
        )
        .await?;
        Self::enqueue_sweep_webhooks(
            &mut tx,
            batch_id,
            "sweep.submitted",
            serde_json::json!({ "event": "sweep.submitted", "batchId": batch_id, "txHash": clean_hash }),
            &clean_hash,
        )
        .await?;
        tx.commit().await?;
        Ok(true)
    }

    pub async fn mark_batch_confirmed(
        &self,
        tenant_id: Uuid,
        batch_id: Uuid,
        tx_hash: Option<&str>,
    ) -> Result<bool, sqlx::Error> {
        let Some(clean_tx) = tx_hash
            .map(|s| s.trim().to_lowercase())
            .filter(|s| !s.is_empty())
        else {
            return Ok(false);
        };
        let mut tx = self.pool.begin().await?;
        let res = sqlx::query(
            "UPDATE sweep_batches
             SET status = 'confirmed', confirmed_at = now(), updated_at = now()
             WHERE id = $1 AND tenant_id = $2 AND status = 'submitted' AND lower(tx_hash) = lower($3)",
        )
        .bind(batch_id)
        .bind(tenant_id)
        .bind(&clean_tx)
        .execute(&mut *tx)
        .await?;

        if res.rows_affected() == 0 {
            tx.rollback().await?;
            return Ok(false);
        }

        Self::finish_confirmed_batch(&mut tx, tenant_id, batch_id, None).await?;
        tx.commit().await?;
        Ok(true)
    }

    /// Shared tail of every confirmed transition (own tx or external
    /// sweep): mark payments/items swept, stamp last_swept_at, audit, and
    /// enqueue exactly one deduped sweep.confirmed webhook per project.
    async fn finish_confirmed_batch(
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        tenant_id: Uuid,
        batch_id: Uuid,
        external_tx_hashes: Option<&[String]>,
    ) -> Result<(), sqlx::Error> {
        sqlx::query(
            "UPDATE payments SET swept_at = now(), updated_at = now() WHERE sweep_batch_id = $1",
        )
        .bind(batch_id)
        .execute(&mut **tx)
        .await?;
        sqlx::query("UPDATE sweep_items SET status = 'swept' WHERE batch_id = $1")
            .bind(batch_id)
            .execute(&mut **tx)
            .await?;
        // Update last_swept_at so SmartSweep max_sweep_wait_secs works accurately!
        sqlx::query(
            "UPDATE sweep_settings s
             SET last_swept_at = now()
             FROM sweep_items i
             JOIN payments p ON p.id = i.payment_id
             WHERE i.batch_id = $1
               AND s.project_id = p.project_id
               AND s.chain_id = i.chain_id
               AND lower(s.token_address) = lower(i.token_address)",
        )
        .bind(batch_id)
        .execute(&mut **tx)
        .await?;
        let brow = sqlx::query(
            "SELECT chain_id, tx_hash, external_tx_hash FROM sweep_batches WHERE id = $1",
        )
        .bind(batch_id)
        .fetch_one(&mut **tx)
        .await?;
        let chain_id: i64 = brow.get("chain_id");
        let tx_hash: Option<String> = brow.get("tx_hash");
        let external_tx_hash: Option<String> = brow.get("external_tx_hash");
        Self::write_audit_tx(
            tx,
            tenant_id,
            "sweep.confirmed",
            serde_json::json!({
                "batchId": batch_id,
                "chainId": chain_id,
                "txHash": tx_hash,
                "externalTxHash": external_tx_hash,
                "externalTxHashes": external_tx_hashes,
            }),
        )
        .await?;
        Self::enqueue_sweep_webhooks(
            tx,
            batch_id,
            "sweep.confirmed",
            serde_json::json!({
                "event": "sweep.confirmed",
                "batchId": batch_id,
                "chainId": chain_id,
                "txHash": external_tx_hash.clone().or(tx_hash),
                "externalTxHash": external_tx_hash,
            }),
            "",
        )
        .await
    }

    /// Deposit rows of one batch, for reconciliation proof (C8.E4).
    pub async fn list_sweep_deposit_rows(
        &self,
        batch_id: Uuid,
    ) -> Result<Vec<SweepDepositRow>, sqlx::Error> {
        let rows = sqlx::query(
            "SELECT d.deposit_address, i.token_address, i.gross_amount
             FROM sweep_items i
             JOIN deposit_addresses d ON d.id = i.deposit_address_id
             WHERE i.batch_id = $1 ORDER BY i.id",
        )
        .bind(batch_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|r| SweepDepositRow {
                deposit_address: r.get("deposit_address"),
                token_address: r.get("token_address"),
                gross_amount: r.get("gross_amount"),
            })
            .collect())
    }

    /// Confirm a batch swept by an external caller (C8.E4). Caller has
    /// already proven zero deposit balances plus factory `Swept` logs;
    /// this only records it, once, from submitted/submission_unknown.
    /// The external hash goes to external_tx_hash: one external tx may
    /// sweep several batches, so it must not hit the tx_hash unique index.
    pub async fn confirm_external_sweep(
        &self,
        tenant_id: Uuid,
        batch_id: Uuid,
        external_tx_hashes: &[String],
    ) -> Result<bool, sqlx::Error> {
        if external_tx_hashes.is_empty() {
            return Ok(false);
        }
        let mut tx = self.pool.begin().await?;
        let res = sqlx::query(
            "UPDATE sweep_batches
             SET status = 'confirmed', confirmed_at = now(), external_tx_hash = $3,
                 last_error = 'reconciled: deposits swept externally (zero balance + factory Swept event)',
                 updated_at = now()
             WHERE id = $1 AND tenant_id = $2
               AND status IN ('submitted', 'submission_unknown')",
        )
        .bind(batch_id)
        .bind(tenant_id)
        .bind(external_tx_hashes[0].to_lowercase())
        .execute(&mut *tx)
        .await?;
        if res.rows_affected() == 0 {
            tx.rollback().await?;
            return Ok(false);
        }
        Self::finish_confirmed_batch(&mut tx, tenant_id, batch_id, Some(external_tx_hashes))
            .await?;
        tx.commit().await?;
        Ok(true)
    }

    /// Transitions a batch to `submission_unknown` on ambiguous relayer timeout/5xx/network drop.
    /// Keeps `payments.sweep_batch_id` LOCKED so funds are NEVER double-queued!
    pub async fn mark_batch_submission_unknown(
        &self,
        tenant_id: Uuid,
        batch_id: Uuid,
        reason: &str,
    ) -> Result<bool, sqlx::Error> {
        let mut tx = self.pool.begin().await?;
        let res = sqlx::query(
            "UPDATE sweep_batches
             SET status = 'submission_unknown', last_error = $3,
                 submission_attempted_at = COALESCE(submission_attempted_at, now()),
                 updated_at = now()
             WHERE id = $1 AND tenant_id = $2 AND status = 'queued'",
        )
        .bind(batch_id)
        .bind(tenant_id)
        .bind(reason)
        .execute(&mut *tx)
        .await?;
        if res.rows_affected() == 0 {
            tx.rollback().await?;
            return Ok(false);
        }
        Self::write_audit_tx(
            &mut tx,
            tenant_id,
            "sweep.submission_unknown",
            serde_json::json!({ "batchId": batch_id, "reason": reason }),
        )
        .await?;
        tx.commit().await?;
        Ok(true)
    }

    pub async fn list_batches_for_polling(
        &self,
        tenant_id: Uuid,
    ) -> Result<Vec<SweepBatchRecord>, sqlx::Error> {
        let rows = sqlx::query(
            "SELECT id, tenant_id, chain_id, status, factory_address, calldata, total_gross,
                    trigger_mode, tx_hash, item_count, confirmed_at, created_at
             FROM sweep_batches
             WHERE tenant_id = $1 AND status IN ('submitted', 'submission_unknown')
             ORDER BY created_at ASC LIMIT 100",
        )
        .bind(tenant_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().map(|r| sweep_batch_record(&r)).collect())
    }

    pub async fn sweep_batch_exists_for_tenant(
        &self,
        tenant_id: Uuid,
        batch_id: Uuid,
    ) -> Result<bool, sqlx::Error> {
        let row = sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(SELECT 1 FROM sweep_batches WHERE id = $1 AND tenant_id = $2)",
        )
        .bind(batch_id)
        .bind(tenant_id)
        .fetch_one(&self.pool)
        .await?;
        Ok(row)
    }

    /// Records a submission attempt before broadcast. Returns true only
    /// for the FIRST attempt: a queued batch that already has
    /// `submission_attempted_at` survived a crash/restart mid-submission,
    /// so a later rejection cannot prove the first attempt never
    /// broadcast and must not unlock payments.
    pub async fn record_batch_submission_attempt(
        &self,
        tenant_id: Uuid,
        batch_id: Uuid,
        idempotency_key: &str,
    ) -> Result<bool, sqlx::Error> {
        let mut tx = self.pool.begin().await?;
        let first = sqlx::query(
            "UPDATE sweep_batches
             SET idempotency_key = COALESCE(idempotency_key, $3),
                 submission_attempted_at = now(),
                 updated_at = now()
             WHERE id = $1 AND tenant_id = $2 AND status = 'queued'
               AND submission_attempted_at IS NULL
               AND (idempotency_key IS NULL OR idempotency_key = $3)",
        )
        .bind(batch_id)
        .bind(tenant_id)
        .bind(idempotency_key)
        .execute(&mut *tx)
        .await?;
        if first.rows_affected() > 0 {
            Self::write_audit_tx(
                &mut tx,
                tenant_id,
                "sweep.submission_attempted",
                serde_json::json!({ "batchId": batch_id, "idempotencyKey": idempotency_key }),
            )
            .await?;
            tx.commit().await?;
            return Ok(true);
        }
        let previous_attempt = sqlx::query(
            "SELECT status = 'queued' AND submission_attempted_at IS NOT NULL AS attempted,
                    COALESCE(idempotency_key = $3, false) AS key_matches
             FROM sweep_batches WHERE id = $1 AND tenant_id = $2",
        )
        .bind(batch_id)
        .bind(tenant_id)
        .bind(idempotency_key)
        .fetch_optional(&mut *tx)
        .await?;
        let Some(previous_attempt) = previous_attempt else {
            tx.rollback().await?;
            return Err(sqlx::Error::RowNotFound);
        };
        let attempted: bool = previous_attempt.get("attempted");
        let key_matches: bool = previous_attempt.get("key_matches");
        if attempted && key_matches {
            tx.commit().await?;
            Ok(false)
        } else if attempted {
            tx.rollback().await?;
            Err(sqlx::Error::Protocol(
                "sweep batch idempotency key does not match recorded key".to_string(),
            ))
        } else {
            tx.rollback().await?;
            Err(sqlx::Error::RowNotFound)
        }
    }

    pub async fn list_queued_batches_for_submission(
        &self,
        tenant_id: Uuid,
    ) -> Result<Vec<SweepBatchRecord>, sqlx::Error> {
        let rows = sqlx::query(
            "SELECT id, tenant_id, chain_id, status, factory_address, calldata, total_gross,
                    trigger_mode, tx_hash, item_count, confirmed_at, created_at
             FROM sweep_batches
             WHERE tenant_id = $1 AND status = 'queued' AND calldata IS NOT NULL AND factory_address IS NOT NULL
             ORDER BY created_at ASC LIMIT 25",
        )
        .bind(tenant_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().map(|r| sweep_batch_record(&r)).collect())
    }

    /// Marks a failed batch and unlocks its payments so they are NEVER permanently trapped.
    /// Manual requeue after broadcast (`submitted`/`submission_unknown`) is blocked unless
    /// `verified_reverted` is true (on-chain receipt returned status `0x0`).
    pub async fn requeue_failed_batch(
        &self,
        tenant_id: Uuid,
        batch_id: Uuid,
        reason: Option<&str>,
    ) -> Result<bool, sqlx::Error> {
        self.requeue_failed_batch_inner(tenant_id, batch_id, reason, "('queued')")
            .await
    }

    pub async fn requeue_reverted_batch(
        &self,
        tenant_id: Uuid,
        batch_id: Uuid,
        reason: &str,
    ) -> Result<bool, sqlx::Error> {
        self.requeue_failed_batch_inner(
            tenant_id,
            batch_id,
            Some(reason),
            "('queued', 'submitted')",
        )
        .await
    }

    /// Safe requeue of a stuck batch (C8.E4): caller proved the recorded
    /// tx is unknown on chain and every deposit still holds its gross.
    pub async fn requeue_unlanded_batch(
        &self,
        tenant_id: Uuid,
        batch_id: Uuid,
        reason: &str,
    ) -> Result<bool, sqlx::Error> {
        self.requeue_failed_batch_inner(
            tenant_id,
            batch_id,
            Some(reason),
            "('submitted', 'submission_unknown')",
        )
        .await
    }

    /// `from_statuses` is always one of the fixed literals above.
    async fn requeue_failed_batch_inner(
        &self,
        tenant_id: Uuid,
        batch_id: Uuid,
        reason: Option<&str>,
        from_statuses: &'static str,
    ) -> Result<bool, sqlx::Error> {
        let mut tx = self.pool.begin().await?;
        let res = sqlx::query(&format!(
            "UPDATE sweep_batches SET status = 'failed', last_error = $3, updated_at = now()
             WHERE id = $1 AND tenant_id = $2 AND status IN {from_statuses}"
        ))
        .bind(batch_id)
        .bind(tenant_id)
        .bind(reason)
        .execute(&mut *tx)
        .await?;
        if res.rows_affected() == 0 {
            tx.rollback().await?;
            return Ok(false);
        }
        sqlx::query("UPDATE payments SET sweep_batch_id = NULL, updated_at = now() WHERE sweep_batch_id = $1")
            .bind(batch_id)
            .execute(&mut *tx)
            .await?;
        sqlx::query("UPDATE sweep_items SET status = 'failed' WHERE batch_id = $1")
            .bind(batch_id)
            .execute(&mut *tx)
            .await?;
        Self::write_audit_tx(
            &mut tx,
            tenant_id,
            "sweep.failed",
            serde_json::json!({ "batchId": batch_id, "reason": reason }),
        )
        .await?;
        Self::enqueue_sweep_webhooks(
            &mut tx,
            batch_id,
            "sweep.failed",
            serde_json::json!({ "event": "sweep.failed", "batchId": batch_id, "reason": reason }),
            "",
        )
        .await?;
        tx.commit().await?;
        Ok(true)
    }
}

impl NodeDb {
    #[allow(clippy::too_many_arguments)]
    pub async fn upsert_sweep_setting(
        &self,
        project_id: Uuid,
        chain_id: i64,
        token_address: &str,
        token_symbol: &str,
        token_decimals: i16,
        activation_balance: &str,
        min_sweep_amount: &str,
        max_sweep_wait_secs: i32,
        fee_status: &str,
        contract_rate_bps: i16,
    ) -> Result<SweepSettingRecord, sqlx::Error> {
        let row = sqlx::query(
            "INSERT INTO sweep_settings (
                id, project_id, chain_id, token_address, token_symbol, token_decimals,
                address_activation_balance, min_sweep_amount, max_sweep_wait_secs,
                fee_status, contract_rate_bps, updated_at
             ) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,now())
             ON CONFLICT (project_id, chain_id, token_address) DO UPDATE SET
                token_symbol = EXCLUDED.token_symbol,
                token_decimals = EXCLUDED.token_decimals,
                address_activation_balance = EXCLUDED.address_activation_balance,
                min_sweep_amount = EXCLUDED.min_sweep_amount,
                max_sweep_wait_secs = EXCLUDED.max_sweep_wait_secs,
                fee_status = EXCLUDED.fee_status,
                contract_rate_bps = EXCLUDED.contract_rate_bps,
                updated_at = now()
             RETURNING id, project_id, chain_id, token_address, token_symbol, token_decimals,
                       address_activation_balance, min_sweep_amount, max_sweep_wait_secs,
                       fee_status, contract_rate_bps, last_swept_at, updated_at",
        )
        .bind(Uuid::new_v4())
        .bind(project_id)
        .bind(chain_id)
        .bind(token_address)
        .bind(token_symbol)
        .bind(token_decimals)
        .bind(activation_balance)
        .bind(min_sweep_amount)
        .bind(max_sweep_wait_secs)
        .bind(fee_status)
        .bind(contract_rate_bps)
        .fetch_one(&self.pool)
        .await?;

        Ok(SweepSettingRecord {
            id: row.get("id"),
            project_id: row.get("project_id"),
            chain_id: row.get("chain_id"),
            token_address: row.get("token_address"),
            token_symbol: row.get("token_symbol"),
            token_decimals: row.get("token_decimals"),
            address_activation_balance: row.get("address_activation_balance"),
            min_sweep_amount: row.get("min_sweep_amount"),
            max_sweep_wait_secs: row.get("max_sweep_wait_secs"),
            fee_status: row.get("fee_status"),
            contract_rate_bps: row.get("contract_rate_bps"),
            last_swept_at: row.get("last_swept_at"),
            updated_at: row.get("updated_at"),
        })
    }

    pub async fn list_sweep_settings(
        &self,
        project_id: Uuid,
    ) -> Result<Vec<SweepSettingRecord>, sqlx::Error> {
        let rows = sqlx::query(
            "SELECT id, project_id, chain_id, token_address, token_symbol, token_decimals,
                    address_activation_balance, min_sweep_amount, max_sweep_wait_secs,
                    fee_status, contract_rate_bps, last_swept_at, updated_at
             FROM sweep_settings WHERE project_id = $1 ORDER BY chain_id, token_symbol",
        )
        .bind(project_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|r| SweepSettingRecord {
                id: r.get("id"),
                project_id: r.get("project_id"),
                chain_id: r.get("chain_id"),
                token_address: r.get("token_address"),
                token_symbol: r.get("token_symbol"),
                token_decimals: r.get("token_decimals"),
                address_activation_balance: r.get("address_activation_balance"),
                min_sweep_amount: r.get("min_sweep_amount"),
                max_sweep_wait_secs: r.get("max_sweep_wait_secs"),
                fee_status: r.get("fee_status"),
                contract_rate_bps: r.get("contract_rate_bps"),
                last_swept_at: r.get("last_swept_at"),
                updated_at: r.get("updated_at"),
            })
            .collect())
    }
}

impl NodeDb {
    /// Age in seconds of the oldest open (not terminal) sweep batch,
    /// for the alerts module. None when no sweep is open.
    pub async fn oldest_open_sweep_age_secs(&self) -> Result<Option<i64>, sqlx::Error> {
        let row = sqlx::query(
            "SELECT EXTRACT(EPOCH FROM (now() - MIN(created_at)))::bigint AS age_secs \
             FROM sweep_batches WHERE status IN ('prepared','submitted')",
        )
        .fetch_one(&self.pool)
        .await?;
        Ok(row.get::<Option<i64>, _>("age_secs"))
    }
}
