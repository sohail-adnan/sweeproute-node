//! The off-ramp driver: creates one conversion job per
//! click and advances it one stage per pass, only on the
//! proof that stage requires. Split out of the parent file
//! for the line cap; the types and traits stay there.

use rust_decimal::prelude::ToPrimitive;
use rust_decimal::Decimal;
use uuid::Uuid;

use super::{
    AdvanceOutcome, ConnectionSnapshot, CreateJob, JobStage, OfframpError, OfframpJob,
    OfframpStore, TransferCall, TransferVerifier,
};
use crate::exchange_conversion::{
    DepositStatus, ExchangeClient, FiatWithdrawalRequest, OrderStatus, SellRequest,
    WithdrawalStatus,
};

/// The off-ramp driver: one job at a time, one stage per pass.
pub struct OfframpDriver<C: ExchangeClient, S: OfframpStore, V: TransferVerifier> {
    client: C,
    store: S,
    verifier: V,
}

/// Fiat minor units (hundredths) for a major-unit amount.
/// Venue amounts are exact at two places in practice; a
/// longer fraction rounds to the nearest minor unit, and the
/// venue's own records remain the amounts of record.
fn fiat_minor(amount: Decimal) -> Option<i64> {
    use rust_decimal::prelude::ToPrimitive;
    (amount * Decimal::from(100)).round().to_i64()
}

/// Token minor units for a major-unit amount at the job's
/// decimals.
fn token_minor(amount: Decimal, decimals: u32) -> Option<i64> {
    use rust_decimal::prelude::ToPrimitive;
    let factor = Decimal::from(10_i64.checked_pow(decimals)?);
    (amount * factor).round().to_i64()
}

impl<C: ExchangeClient, S: OfframpStore, V: TransferVerifier> OfframpDriver<C, S, V> {
    /// Bind a venue client, a store and a chain verifier.
    pub fn new(client: C, store: S, verifier: V) -> Self {
        Self {
            client,
            store,
            verifier,
        }
    }

    /// The click: fetch the deposit address, take a quote
    /// when the venue offers one, persist the job in
    /// `awaiting_transfer`, and return it with the transfer
    /// call for the merchant's signature. If the venue cannot
    /// give a deposit address, no job is created and the
    /// click fails with the venue's reason.
    ///
    /// # Errors
    /// Returns [`OfframpError`] on invalid input, venue
    /// failure or persistence failure.
    pub async fn create_job(
        &self,
        input: CreateJob,
        now: i64,
    ) -> Result<(OfframpJob, TransferCall), OfframpError> {
        if input.amount_minor <= 0 {
            return Err(OfframpError::Invalid("amount must be positive".to_string()));
        }
        let deposit = self
            .client
            .deposit_address(&input.asset, &input.network)
            .await?;
        let amount = Decimal::new(input.amount_minor, input.decimals);
        let quote = self
            .client
            .quote_sell(&SellRequest {
                asset: input.asset.clone(),
                fiat_currency: input.connection.fiat_currency.clone(),
                amount,
                rule: input.connection.sell_rule,
            })
            .await
            .ok()
            .flatten();
        let (estimate_rate, estimate_fiat_minor, estimate_fee_minor) = match quote {
            Some(quote) => (
                Some(quote.rate),
                fiat_minor(quote.expected_fiat),
                quote.fee_estimate.and_then(fiat_minor),
            ),
            None => (None, None, None),
        };
        let job = OfframpJob {
            id: input.id,
            tenant_id: input.tenant_id,
            project_id: input.project_id,
            connection_id: input.connection.id,
            wallet_entry_id: input.wallet_entry_id.clone(),
            wallet_address: input.wallet_address.clone(),
            chain_id: input.chain_id,
            asset: input.asset.clone(),
            network: input.network.clone(),
            decimals: input.decimals,
            amount_minor: input.amount_minor,
            fiat_currency: input.connection.fiat_currency.clone(),
            sell_rule: input.connection.sell_rule,
            exchange_bank_id: input.connection.exchange_bank_id.clone(),
            deposit_address: deposit.address.clone(),
            deposit_memo: deposit.memo.clone(),
            estimate_rate,
            estimate_fiat_minor,
            estimate_fee_minor,
            transfer_tx_hash: None,
            exchange_deposit_id: None,
            credited_amount_minor: None,
            sell_order_id: None,
            gross_fiat_minor: None,
            trading_fee_fiat_minor: None,
            net_fiat_minor: None,
            withdrawal_id: None,
            withdrawal_fee_fiat_minor: None,
            final_fiat_minor: None,
            stage: JobStage::AwaitingTransfer,
            failed_stage: None,
            failure_reason: None,
            created_at: now,
            updated_at: now,
        };
        self.store.create_job(&job).await?;
        self.store
            .audit(
                job.tenant_id,
                "offramp.job.created",
                serde_json::json!({
                    "jobId": job.id.to_string(),
                    "actor": input.actor,
                    "projectId": job.project_id.to_string(),
                    "asset": job.asset,
                    "chainId": job.chain_id,
                    "amountMinor": job.amount_minor,
                    "fiatCurrency": job.fiat_currency,
                    "estimateFiatMinor": job.estimate_fiat_minor,
                }),
            )
            .await?;
        let call = TransferCall {
            wallet_address: input.wallet_address,
            asset: input.asset,
            to: deposit.address,
            amount_minor: input.amount_minor,
        };
        Ok((job, call))
    }

    /// Record the merchant's signed transfer. Only valid from
    /// `awaiting_transfer`; the stage proof (receipt + venue
    /// credit) is checked by `advance`, not here.
    ///
    /// # Errors
    /// Returns [`OfframpError`] when the job is missing, in
    /// the wrong stage, or persistence fails.
    pub async fn submit_transfer(
        &self,
        job_id: Uuid,
        tx_hash: &str,
        actor: &str,
        now: i64,
    ) -> Result<OfframpJob, OfframpError> {
        if tx_hash.trim().is_empty() {
            return Err(OfframpError::Invalid(
                "a transaction hash is required".to_string(),
            ));
        }
        let mut job = self.load(job_id).await?;
        if job.is_terminal() || job.stage != JobStage::AwaitingTransfer {
            return Err(OfframpError::Invalid(format!(
                "job is in stage {}, not awaiting_transfer",
                job.stage.as_str()
            )));
        }
        job.transfer_tx_hash = Some(tx_hash.trim().to_string());
        job.stage = JobStage::TransferSubmitted;
        job.updated_at = now;
        self.store.save_job(&job).await?;
        self.store
            .audit(
                job.tenant_id,
                "offramp.job.transfer_submitted",
                serde_json::json!({
                    "jobId": job.id.to_string(),
                    "actor": actor,
                    "txHash": tx_hash.trim(),
                }),
            )
            .await?;
        Ok(job)
    }

    /// Advance the job by at most one stage, on proof only.
    ///
    /// # Errors
    /// Returns [`OfframpError`] when the job is missing or
    /// persistence fails. Venue failures inside a stage halt
    /// the job and are reported through the outcome, not the
    /// error channel.
    pub async fn advance(
        &self,
        job_id: Uuid,
        now: i64,
    ) -> Result<(OfframpJob, AdvanceOutcome), OfframpError> {
        let mut job = self.load(job_id).await?;
        if job.is_terminal() || job.stage == JobStage::AwaitingTransfer {
            return Ok((job, AdvanceOutcome::NoChange));
        }
        let outcome = match job.stage {
            JobStage::TransferSubmitted => self.advance_transfer(&mut job, now).await?,
            JobStage::Credited => self.advance_sell(&mut job, now).await?,
            JobStage::SellPlaced => self.advance_fill(&mut job, now).await?,
            JobStage::Sold => self.advance_withdrawal(&mut job, now).await?,
            JobStage::WithdrawalRequested => self.advance_completion(&mut job, now).await?,
            JobStage::AwaitingTransfer | JobStage::Completed => AdvanceOutcome::NoChange,
        };
        Ok((job, outcome))
    }

    async fn load(&self, job_id: Uuid) -> Result<OfframpJob, OfframpError> {
        self.store.job(job_id).await?.ok_or(OfframpError::NotFound)
    }

    async fn halt(
        &self,
        job: &mut OfframpJob,
        reason: String,
        now: i64,
    ) -> Result<AdvanceOutcome, OfframpError> {
        let stage = job.stage;
        job.failed_stage = Some(stage);
        job.failure_reason = Some(reason.clone());
        job.updated_at = now;
        self.store.save_job(job).await?;
        self.store
            .audit(
                job.tenant_id,
                "offramp.job.failed",
                serde_json::json!({
                    "jobId": job.id.to_string(),
                    "failedStage": stage.as_str(),
                    "reason": reason,
                }),
            )
            .await?;
        Ok(AdvanceOutcome::Halted(stage))
    }

    async fn transition(
        &self,
        job: &mut OfframpJob,
        stage: JobStage,
        action: &str,
        details: serde_json::Value,
        now: i64,
    ) -> Result<AdvanceOutcome, OfframpError> {
        job.stage = stage;
        job.updated_at = now;
        self.store.save_job(job).await?;
        self.store.audit(job.tenant_id, action, details).await?;
        Ok(AdvanceOutcome::Advanced(stage))
    }

    async fn advance_transfer(
        &self,
        job: &mut OfframpJob,
        now: i64,
    ) -> Result<AdvanceOutcome, OfframpError> {
        let Some(tx_hash) = job.transfer_tx_hash.clone() else {
            return Ok(AdvanceOutcome::NoChange);
        };
        if !self
            .verifier
            .transfer_confirmed(job.chain_id, &tx_hash)
            .await?
        {
            return Ok(AdvanceOutcome::NoChange);
        }
        let Some(deposit) = self.client.deposit_by_tx(&tx_hash).await? else {
            return Ok(AdvanceOutcome::NoChange);
        };
        match deposit.status {
            crate::exchange_conversion::DepositStatus::Credited => {
                let Some(amount) = deposit.credited_amount else {
                    return self
                        .halt(
                            job,
                            "the exchange reported the deposit credited without an amount"
                                .to_string(),
                            now,
                        )
                        .await;
                };
                let Some(credited) = token_minor(amount, job.decimals) else {
                    return self
                        .halt(
                            job,
                            "the exchange credited an amount this node cannot record".to_string(),
                            now,
                        )
                        .await;
                };
                job.exchange_deposit_id = Some(deposit.deposit_id.clone());
                job.credited_amount_minor = Some(credited);
                let sent = job.amount_minor;
                self.transition(
                    job,
                    JobStage::Credited,
                    "offramp.job.credited",
                    serde_json::json!({
                        "jobId": job.id.to_string(),
                        "depositId": deposit.deposit_id,
                        "creditedAmountMinor": credited,
                        "sentAmountMinor": sent,
                    }),
                    now,
                )
                .await
            }
            crate::exchange_conversion::DepositStatus::Rejected => {
                self.halt(job, "the exchange rejected the deposit".to_string(), now)
                    .await
            }
            crate::exchange_conversion::DepositStatus::Pending
            | crate::exchange_conversion::DepositStatus::Unknown => Ok(AdvanceOutcome::NoChange),
        }
    }

    async fn advance_sell(
        &self,
        job: &mut OfframpJob,
        now: i64,
    ) -> Result<AdvanceOutcome, OfframpError> {
        let Some(minor) = job.sellable_minor() else {
            return self
                .halt(
                    job,
                    "the exchange credited no amount, so there is nothing to sell".to_string(),
                    now,
                )
                .await;
        };
        let request = SellRequest {
            asset: job.asset.clone(),
            fiat_currency: job.fiat_currency.clone(),
            amount: job.token_amount(minor),
            rule: job.sell_rule,
        };
        match self.client.place_sell(&request).await {
            Ok(order) => {
                job.sell_order_id = Some(order.order_id.clone());
                self.transition(
                    job,
                    JobStage::SellPlaced,
                    "offramp.job.sell_placed",
                    serde_json::json!({
                        "jobId": job.id.to_string(),
                        "orderId": order.order_id,
                        "amountMinor": minor,
                    }),
                    now,
                )
                .await
            }
            Err(error) => self.halt(job, error.to_string(), now).await,
        }
    }

    async fn advance_fill(
        &self,
        job: &mut OfframpJob,
        now: i64,
    ) -> Result<AdvanceOutcome, OfframpError> {
        let Some(order_id) = job.sell_order_id.clone() else {
            return Ok(AdvanceOutcome::NoChange);
        };
        let order = match self.client.order_status(&order_id).await {
            Ok(order) => order,
            Err(error) => return self.halt(job, error.to_string(), now).await,
        };
        match order.status {
            OrderStatus::Filled => {
                let (Some(gross), Some(net)) = (order.gross_fiat, order.net_fiat) else {
                    return self
                        .halt(
                            job,
                            "the venue reported the sell filled without fiat amounts".to_string(),
                            now,
                        )
                        .await;
                };
                job.gross_fiat_minor = fiat_minor(gross);
                job.trading_fee_fiat_minor = order.trading_fee_fiat.and_then(fiat_minor);
                job.net_fiat_minor = fiat_minor(net);
                self.transition(
                    job,
                    JobStage::Sold,
                    "offramp.job.sold",
                    serde_json::json!({
                        "jobId": job.id.to_string(),
                        "orderId": order_id,
                        "grossFiatMinor": job.gross_fiat_minor,
                        "tradingFeeFiatMinor": job.trading_fee_fiat_minor,
                        "netFiatMinor": job.net_fiat_minor,
                    }),
                    now,
                )
                .await
            }
            OrderStatus::Rejected => {
                self.halt(job, "the venue rejected the sell order".to_string(), now)
                    .await
            }
            OrderStatus::Placed | OrderStatus::Unknown => Ok(AdvanceOutcome::NoChange),
        }
    }

    async fn advance_withdrawal(
        &self,
        job: &mut OfframpJob,
        now: i64,
    ) -> Result<AdvanceOutcome, OfframpError> {
        let Some(net_minor) = job.net_fiat_minor else {
            return self
                .halt(job, "the sell recorded no net fiat amount".to_string(), now)
                .await;
        };
        let amount = Decimal::new(net_minor, 2);
        let request = FiatWithdrawalRequest {
            fiat_currency: job.fiat_currency.clone(),
            amount,
            bank_account_id: job.exchange_bank_id.clone(),
        };
        match self.client.request_fiat_withdrawal(&request).await {
            Ok(withdrawal) => {
                job.withdrawal_id = Some(withdrawal.withdrawal_id.clone());
                job.withdrawal_fee_fiat_minor = withdrawal.fee.and_then(fiat_minor);
                self.transition(
                    job,
                    JobStage::WithdrawalRequested,
                    "offramp.job.withdrawal_requested",
                    serde_json::json!({
                        "jobId": job.id.to_string(),
                        "withdrawalId": withdrawal.withdrawal_id,
                        "amountFiatMinor": net_minor,
                        "bankAccountId": job.exchange_bank_id,
                    }),
                    now,
                )
                .await
            }
            Err(error) => self.halt(job, error.to_string(), now).await,
        }
    }

    async fn advance_completion(
        &self,
        job: &mut OfframpJob,
        now: i64,
    ) -> Result<AdvanceOutcome, OfframpError> {
        let Some(withdrawal_id) = job.withdrawal_id.clone() else {
            return Ok(AdvanceOutcome::NoChange);
        };
        let withdrawal = match self.client.fiat_withdrawal_status(&withdrawal_id).await {
            Ok(withdrawal) => withdrawal,
            Err(error) => return self.halt(job, error.to_string(), now).await,
        };
        match withdrawal.status {
            crate::exchange_conversion::WithdrawalStatus::Completed => {
                if let Some(fee) = withdrawal.fee {
                    job.withdrawal_fee_fiat_minor = fiat_minor(fee);
                }
                let Some(net) = job.net_fiat_minor else {
                    return self
                        .halt(job, "the sell recorded no net fiat amount".to_string(), now)
                        .await;
                };
                let fee = job.withdrawal_fee_fiat_minor.unwrap_or_default();
                job.final_fiat_minor = Some(net - fee);
                self.transition(
                    job,
                    JobStage::Completed,
                    "offramp.job.completed",
                    serde_json::json!({
                        "jobId": job.id.to_string(),
                        "withdrawalId": withdrawal_id,
                        "finalFiatMinor": job.final_fiat_minor,
                        "withdrawalFeeFiatMinor": job.withdrawal_fee_fiat_minor,
                    }),
                    now,
                )
                .await
            }
            crate::exchange_conversion::WithdrawalStatus::Rejected => {
                self.halt(
                    job,
                    "the venue rejected the fiat withdrawal".to_string(),
                    now,
                )
                .await
            }
            crate::exchange_conversion::WithdrawalStatus::Requested
            | crate::exchange_conversion::WithdrawalStatus::Unknown => Ok(AdvanceOutcome::NoChange),
        }
    }
}
