//! Database store for foundation payouts (feature
//! `payouts`, off by default): the `foundation_payouts`
//! table from `migrations/0016_foundation_payouts.sql` is
//! the only place payout records live. The API layer holds
//! no payout state.
//!
//! Every method follows the same order as the domain rules
//! in `crate::foundation_payouts`: load the row, check the
//! actor's tenant and project against it, run the domain
//! transition on the loaded record, and only then write.
//! Mutations run in a transaction that locks the row
//! (`FOR UPDATE`), so a refused call writes nothing and a
//! concurrent approver cannot slip between the check and
//! the write. Updates are additionally guarded by the
//! status the domain transition started from.

use super::{NodeDb, Row, Uuid};
use crate::foundation_payouts::{
    CreatePayoutInput, OtpChallenge, Payout, PayoutActor, PayoutError, PayoutStatus,
};
use time::OffsetDateTime;

const PAYOUT_COLUMNS: &str = "id, tenant_id, project_id, chain_id, token_address, \
    token_symbol, token_decimals, amount, recipient_address, recipient_checksum, \
    maker_user_id, approver_user_id, status, idempotency_key, otp_code_hash, \
    otp_expires_at, otp_used_at, tx_hash, created_at, approved_at, updated_at";

fn store_error(error: &sqlx::Error) -> PayoutError {
    PayoutError::Store(error.to_string())
}

fn is_unique_violation(error: &sqlx::Error) -> bool {
    error
        .as_database_error()
        .is_some_and(|db_error| db_error.code().is_some_and(|code| code == "23505"))
}

fn payout_record(row: &sqlx::postgres::PgRow) -> Result<Payout, PayoutError> {
    let status_text: String = row.get("status");
    let status = PayoutStatus::parse(&status_text).ok_or_else(|| {
        PayoutError::Store(format!(
            "stored payout status {status_text:?} is not a state this packet can represent"
        ))
    })?;
    let otp = match (
        row.get::<Option<String>, _>("otp_code_hash"),
        row.get::<Option<OffsetDateTime>, _>("otp_expires_at"),
    ) {
        (Some(code_hash_hex), Some(expires_at)) => Some(OtpChallenge::from_store(
            code_hash_hex,
            expires_at,
            row.get::<Option<OffsetDateTime>, _>("otp_used_at"),
        )),
        _ => None,
    };
    Ok(Payout::from_store(
        row.get("id"),
        status,
        row.get("tenant_id"),
        row.get("created_at"),
        row.get("project_id"),
        row.get("chain_id"),
        row.get("updated_at"),
        row.get("token_address"),
        row.get("amount"),
        row.get("token_symbol"),
        row.get("approved_at"),
        i64::from(row.get::<i16, _>("token_decimals")),
        row.get("recipient_address"),
        row.get("approver_user_id"),
        row.get("recipient_checksum"),
        row.get("maker_user_id"),
        row.get("idempotency_key"),
        row.get("tx_hash"),
        otp,
    ))
}

impl NodeDb {
    /// Create a draft payout row for the actor's own tenant
    /// and project. Validation, the testnet check and the
    /// recipient checksum run in [`Payout::new_draft`]
    /// before the insert, and the `(tenant_id,
    /// idempotency_key)` unique constraint is the second
    /// line against duplicate creates.
    pub async fn create_payout(
        &self,
        actor: &PayoutActor,
        input: &CreatePayoutInput,
        payout_id: Uuid,
        now: OffsetDateTime,
    ) -> Result<Payout, PayoutError> {
        let payout = Payout::new_draft(actor, input, payout_id, now)?;
        let token_decimals = i16::try_from(payout.token_decimals())
            .map_err(|_| PayoutError::Validation("token_decimals out of range".to_string()))?;
        sqlx::query(&format!(
            "INSERT INTO foundation_payouts ({PAYOUT_COLUMNS}) \
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14, \
                     NULL,NULL,NULL,NULL,$15,NULL,$16)"
        ))
        .bind(payout.id())
        .bind(payout.tenant_id())
        .bind(payout.project_id())
        .bind(payout.chain_id())
        .bind(payout.token_address())
        .bind(payout.token_symbol())
        .bind(token_decimals)
        .bind(payout.amount())
        .bind(payout.recipient_address())
        .bind(payout.recipient_checksum())
        .bind(payout.maker_user_id())
        .bind(payout.approver_user_id())
        .bind(payout.status().as_str())
        .bind(payout.idempotency_key())
        .bind(payout.created_at())
        .bind(payout.updated_at())
        .execute(&self.pool)
        .await
        .map_err(|error| {
            if is_unique_violation(&error) {
                PayoutError::IdempotencyConflict
            } else {
                store_error(&error)
            }
        })?;
        self.get_payout(actor, payout.id()).await
    }

    /// Read one payout, scoped to the actor. A row from
    /// another tenant or project is refused, exactly as a
    /// missing row is distinguished by `NotFound` only when
    /// no row exists at all.
    pub async fn get_payout(
        &self,
        actor: &PayoutActor,
        payout_id: Uuid,
    ) -> Result<Payout, PayoutError> {
        let row = sqlx::query(&format!(
            "SELECT {PAYOUT_COLUMNS} FROM foundation_payouts WHERE id = $1"
        ))
        .bind(payout_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(|error| store_error(&error))?;
        let Some(row) = row else {
            return Err(PayoutError::NotFound);
        };
        let payout = payout_record(&row)?;
        payout.check_scope(actor)?;
        Ok(payout)
    }

    /// List the actor's own tenant/project payouts only.
    pub async fn list_payouts(&self, actor: &PayoutActor) -> Result<Vec<Payout>, PayoutError> {
        let rows = sqlx::query(&format!(
            "SELECT {PAYOUT_COLUMNS} FROM foundation_payouts \
             WHERE tenant_id = $1 AND project_id = $2 ORDER BY created_at ASC, id ASC"
        ))
        .bind(actor.tenant)
        .bind(actor.project)
        .fetch_all(&self.pool)
        .await
        .map_err(|error| store_error(&error))?;
        rows.iter().map(payout_record).collect()
    }

    /// Load one row inside a transaction and lock it, so
    /// the check-then-write sequence in the callers below
    /// is atomic.
    async fn load_payout_for_update(
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        payout_id: Uuid,
    ) -> Result<Payout, PayoutError> {
        let row = sqlx::query(&format!(
            "SELECT {PAYOUT_COLUMNS} FROM foundation_payouts WHERE id = $1 FOR UPDATE"
        ))
        .bind(payout_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(|error| store_error(&error))?;
        let Some(row) = row else {
            return Err(PayoutError::NotFound);
        };
        payout_record(&row)
    }

    /// Issue (or re-issue) the approval one-time code for a
    /// draft payout and persist only its hash, expiry and
    /// (cleared) use time. Scope and state are checked on
    /// the locked row before the update runs.
    pub async fn issue_payout_otp(
        &self,
        actor: &PayoutActor,
        payout_id: Uuid,
        entropy: &[u8],
        now: OffsetDateTime,
    ) -> Result<crate::foundation_payouts::IssuedOtp, PayoutError> {
        let mut tx = self.pool.begin().await.map_err(|e| store_error(&e))?;
        let mut payout = Self::load_payout_for_update(&mut tx, payout_id).await?;
        let issued = payout.issue_otp(actor, entropy, now)?;
        let challenge = payout.otp().ok_or_else(|| {
            PayoutError::Store("one-time code challenge missing after issue".to_string())
        })?;
        let updated = sqlx::query(
            "UPDATE foundation_payouts \
             SET otp_code_hash = $2, otp_expires_at = $3, otp_used_at = NULL, updated_at = $4 \
             WHERE id = $1 AND status = 'draft'",
        )
        .bind(payout_id)
        .bind(challenge.code_hash_hex())
        .bind(challenge.expires_at())
        .bind(payout.updated_at())
        .execute(&mut *tx)
        .await
        .map_err(|e| store_error(&e))?;
        if updated.rows_affected() != 1 {
            return Err(PayoutError::InvalidTransition);
        }
        tx.commit().await.map_err(|e| store_error(&e))?;
        Ok(issued)
    }

    /// Approve a draft payout. The domain transition on the
    /// locked row enforces scope, maker-checker and the
    /// one-time code (single use, expiry) before anything
    /// is written; the update then records the approver,
    /// the approval time and the code's use time in one
    /// guarded write.
    pub async fn approve_payout(
        &self,
        actor: &PayoutActor,
        payout_id: Uuid,
        otp_code: &str,
        now: OffsetDateTime,
    ) -> Result<Payout, PayoutError> {
        let mut tx = self.pool.begin().await.map_err(|e| store_error(&e))?;
        let mut payout = Self::load_payout_for_update(&mut tx, payout_id).await?;
        payout.approve(actor, otp_code, now)?;
        let used_at = payout.otp().and_then(OtpChallenge::used_at);
        let updated = sqlx::query(
            "UPDATE foundation_payouts \
             SET approver_user_id = $2, status = 'approved', approved_at = $3, \
                 otp_used_at = $4, updated_at = $5 \
             WHERE id = $1 AND status = 'draft' AND otp_used_at IS NULL",
        )
        .bind(payout_id)
        .bind(payout.approver_user_id())
        .bind(payout.approved_at())
        .bind(used_at)
        .bind(payout.updated_at())
        .execute(&mut *tx)
        .await
        .map_err(|e| store_error(&e))?;
        if updated.rows_affected() != 1 {
            return Err(PayoutError::InvalidTransition);
        }
        tx.commit().await.map_err(|e| store_error(&e))?;
        Ok(payout)
    }

    /// Submit an approved payout. No chain submitter is
    /// wired in this packet, so after the scope and state
    /// checks this always refuses with
    /// [`PayoutError::NotSubmitted`] and writes nothing:
    /// the row stays `approved` with a null transaction
    /// hash.
    pub async fn submit_payout(
        &self,
        actor: &PayoutActor,
        payout_id: Uuid,
    ) -> Result<Payout, PayoutError> {
        let payout = self.get_payout(actor, payout_id).await?;
        payout.submit(actor)?;
        Ok(payout)
    }
}
