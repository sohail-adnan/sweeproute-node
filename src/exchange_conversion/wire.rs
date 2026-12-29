//! The reqwest wire implementation of [`ExchangeClient`]
//! for [`ReqwestExchangeClient`]: the documented JSON shape
//! from the parent module docs, for both the operator
//! conversion leg and the merchant off-ramp leg. Split out
//! of the parent file for the line cap; the trait and the
//! types stay there.

use rust_decimal::Decimal;

use super::offramp;
use super::{
    ConversionOrder, ConversionRequest, DepositAddress, DepositStatus, ExchangeClient,
    ExchangeDeposit, ExchangeEnvironment, ExchangeError, FiatWithdrawal, FiatWithdrawalRequest,
    OrderStatus, ReqwestExchangeClient, SellQuote, SellRequest, SellRule, WithdrawalStatus,
};

impl ReqwestExchangeClient {
    async fn json_value(response: reqwest::Response) -> Result<serde_json::Value, ExchangeError> {
        if !response.status().is_success() {
            return Err(ExchangeError::Transport(format!(
                "venue returned HTTP {}",
                response.status().as_u16()
            )));
        }
        response
            .json()
            .await
            .map_err(|e| ExchangeError::Transport(e.without_url().to_string()))
    }

    async fn send_order_json(
        &self,
        response: reqwest::Response,
    ) -> Result<ConversionOrder, ExchangeError> {
        let value = Self::json_value(response).await?;
        let order_id = value
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| ExchangeError::Transport("order response missing id".to_string()))?
            .to_string();
        let status = value
            .get("status")
            .and_then(|v| v.as_str())
            .map_or(OrderStatus::Unknown, OrderStatus::from_wire);
        Ok(ConversionOrder {
            order_id,
            status,
            filled_amount: offramp::decimal_field(&value, "filledAmount"),
            gross_fiat: offramp::decimal_field(&value, "grossFiat"),
            trading_fee_fiat: offramp::decimal_field(&value, "tradingFeeFiat"),
            net_fiat: offramp::decimal_field(&value, "netFiat"),
        })
    }

    async fn withdrawal_json(
        &self,
        response: reqwest::Response,
    ) -> Result<FiatWithdrawal, ExchangeError> {
        let value = Self::json_value(response).await?;
        let withdrawal_id = value
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| ExchangeError::Transport("withdrawal response missing id".to_string()))?
            .to_string();
        let status = value
            .get("status")
            .and_then(|v| v.as_str())
            .map_or(WithdrawalStatus::Unknown, WithdrawalStatus::from_wire);
        let amount = offramp::decimal_field(&value, "amount").ok_or_else(|| {
            ExchangeError::Transport("withdrawal response missing amount".to_string())
        })?;
        Ok(FiatWithdrawal {
            withdrawal_id,
            status,
            amount,
            fee: offramp::decimal_field(&value, "fee"),
        })
    }
}

impl ExchangeClient for ReqwestExchangeClient {
    fn environment(&self) -> ExchangeEnvironment {
        self.environment
    }

    async fn place_conversion(
        &self,
        request: &ConversionRequest,
    ) -> Result<ConversionOrder, ExchangeError> {
        if request.amount <= Decimal::ZERO {
            return Err(ExchangeError::InvalidRequest(
                "amount must be positive".to_string(),
            ));
        }
        let key = self.api_key()?;
        let response = self
            .http
            .post(format!("{}/v1/orders", self.base_url))
            .header("X-API-Key", key)
            .json(&serde_json::json!({
                "fromCurrency": request.from_currency,
                "toAsset": request.to_asset,
                "amount": request.amount.to_string(),
                "type": "market",
            }))
            .send()
            .await
            .map_err(|e| ExchangeError::Transport(e.without_url().to_string()))?;
        self.send_order_json(response).await
    }

    async fn order_status(&self, order_id: &str) -> Result<ConversionOrder, ExchangeError> {
        let key = self.api_key()?;
        let response = self
            .http
            .get(format!("{}/v1/orders/{order_id}", self.base_url))
            .header("X-API-Key", key)
            .send()
            .await
            .map_err(|e| ExchangeError::Transport(e.without_url().to_string()))?;
        self.send_order_json(response).await
    }

    async fn deposit_address(
        &self,
        asset: &str,
        network: &str,
    ) -> Result<DepositAddress, ExchangeError> {
        let key = self.api_key()?;
        let response = self
            .http
            .get(format!("{}/v1/deposit-addresses", self.base_url))
            .header("X-API-Key", key)
            .query(&[("asset", asset), ("network", network)])
            .send()
            .await
            .map_err(|e| ExchangeError::Transport(e.without_url().to_string()))?;
        let value = Self::json_value(response).await?;
        let address = value
            .get("address")
            .and_then(|v| v.as_str())
            .ok_or_else(|| {
                ExchangeError::Transport("deposit address response missing address".to_string())
            })?
            .to_string();
        Ok(DepositAddress {
            address,
            network: value
                .get("network")
                .and_then(|v| v.as_str())
                .unwrap_or(network)
                .to_string(),
            memo: value
                .get("memo")
                .and_then(|v| v.as_str())
                .map(str::to_string),
        })
    }

    async fn deposit_by_tx(&self, tx_hash: &str) -> Result<Option<ExchangeDeposit>, ExchangeError> {
        let key = self.api_key()?;
        let response = self
            .http
            .get(format!("{}/v1/deposits", self.base_url))
            .header("X-API-Key", key)
            .query(&[("txHash", tx_hash)])
            .send()
            .await
            .map_err(|e| ExchangeError::Transport(e.without_url().to_string()))?;
        if response.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(None);
        }
        let value = Self::json_value(response).await?;
        let deposit_id = value
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| ExchangeError::Transport("deposit response missing id".to_string()))?
            .to_string();
        let status = value
            .get("status")
            .and_then(|v| v.as_str())
            .map_or(DepositStatus::Unknown, DepositStatus::from_wire);
        Ok(Some(ExchangeDeposit {
            deposit_id,
            status,
            credited_amount: offramp::decimal_field(&value, "creditedAmount"),
        }))
    }

    async fn quote_sell(&self, request: &SellRequest) -> Result<Option<SellQuote>, ExchangeError> {
        let key = self.api_key()?;
        let amount = request.amount.to_string();
        let response = self
            .http
            .get(format!("{}/v1/quotes/sell", self.base_url))
            .header("X-API-Key", key)
            .query(&[
                ("asset", request.asset.as_str()),
                ("fiatCurrency", request.fiat_currency.as_str()),
                ("amount", amount.as_str()),
            ])
            .send()
            .await
            .map_err(|e| ExchangeError::Transport(e.without_url().to_string()))?;
        if response.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(None);
        }
        let value = Self::json_value(response).await?;
        let rate = offramp::decimal_field(&value, "rate")
            .ok_or_else(|| ExchangeError::Transport("quote response missing rate".to_string()))?;
        let expected_fiat = offramp::decimal_field(&value, "expectedFiat").ok_or_else(|| {
            ExchangeError::Transport("quote response missing expectedFiat".to_string())
        })?;
        Ok(Some(SellQuote {
            rate,
            expected_fiat,
            fee_estimate: offramp::decimal_field(&value, "feeEstimate"),
        }))
    }

    async fn place_sell(&self, request: &SellRequest) -> Result<ConversionOrder, ExchangeError> {
        if request.amount <= Decimal::ZERO {
            return Err(ExchangeError::InvalidRequest(
                "amount must be positive".to_string(),
            ));
        }
        let (order_type, limit_rate) = match request.rule {
            SellRule::Market => ("market", None),
            SellRule::Limit { floor_rate } => ("limit", Some(floor_rate.to_string())),
        };
        let key = self.api_key()?;
        let response = self
            .http
            .post(format!("{}/v1/sell-orders", self.base_url))
            .header("X-API-Key", key)
            .json(&serde_json::json!({
                "asset": request.asset,
                "fiatCurrency": request.fiat_currency,
                "amount": request.amount.to_string(),
                "type": order_type,
                "limitRate": limit_rate,
            }))
            .send()
            .await
            .map_err(|e| ExchangeError::Transport(e.without_url().to_string()))?;
        self.send_order_json(response).await
    }

    async fn request_fiat_withdrawal(
        &self,
        request: &FiatWithdrawalRequest,
    ) -> Result<FiatWithdrawal, ExchangeError> {
        if request.amount <= Decimal::ZERO {
            return Err(ExchangeError::InvalidRequest(
                "amount must be positive".to_string(),
            ));
        }
        if request.bank_account_id.trim().is_empty() {
            return Err(ExchangeError::InvalidRequest(
                "a registered bank account id is required".to_string(),
            ));
        }
        let key = self.api_key()?;
        let response = self
            .http
            .post(format!("{}/v1/fiat-withdrawals", self.base_url))
            .header("X-API-Key", key)
            .json(&serde_json::json!({
                "fiatCurrency": request.fiat_currency,
                "amount": request.amount.to_string(),
                "bankAccountId": request.bank_account_id,
            }))
            .send()
            .await
            .map_err(|e| ExchangeError::Transport(e.without_url().to_string()))?;
        self.withdrawal_json(response).await
    }

    async fn fiat_withdrawal_status(
        &self,
        withdrawal_id: &str,
    ) -> Result<FiatWithdrawal, ExchangeError> {
        let key = self.api_key()?;
        let response = self
            .http
            .get(format!(
                "{}/v1/fiat-withdrawals/{withdrawal_id}",
                self.base_url
            ))
            .header("X-API-Key", key)
            .send()
            .await
            .map_err(|e| ExchangeError::Transport(e.without_url().to_string()))?;
        self.withdrawal_json(response).await
    }
}
