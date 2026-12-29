//! Database layer for the Gmail bank-alert channel (feature
//! `fiat-gmail`): connection rows and single-use OAuth state
//! nonces (migration 0023).
//!
//! Token values never live here. A connection row holds only
//! the secret-provider reference and fingerprint for the OAuth
//! access and refresh tokens (the C13 rule, same as webhook
//! secrets and Shopify tokens); the values live in the secret
//! provider. No mail content is stored: a connection row
//! carries the connected address, the merchant's sender
//! allowlist and the poll watermark, nothing else.

use super::{NodeDb, OffsetDateTime, Row, Uuid};

/// One connected Gmail mailbox for bank alerts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GmailConnectionRecord {
    pub id: Uuid,
    pub tenant_id: Uuid,
    /// None: the operator's own connection. Some: a merchant
    /// connection owned by that project.
    pub project_id: Option<Uuid>,
    pub email_address: String,
    pub access_token_ref: Option<String>,
    pub access_token_fingerprint: Option<String>,
    pub refresh_token_ref: Option<String>,
    pub refresh_token_fingerprint: Option<String>,
    pub token_expires_at: Option<OffsetDateTime>,
    /// The merchant's alert sender allowlist, as stored: a JSON
    /// array of `{"sender", "dkimDomain"}` pairs.
    pub allowlist: serde_json::Value,
    /// Gmail historyId watermark of the last successful poll.
    pub history_id: Option<String>,
    pub status: String,
    pub last_polled_at: Option<OffsetDateTime>,
    pub last_error: Option<String>,
    pub created_at: OffsetDateTime,
}

const CONNECTION_COLUMNS: &str = "id, tenant_id, project_id, email_address, \
    access_token_ref, access_token_fingerprint, refresh_token_ref, \
    refresh_token_fingerprint, token_expires_at, allowlist, history_id, \
    status, last_polled_at, last_error, created_at";

fn connection_record(row: &sqlx::postgres::PgRow) -> GmailConnectionRecord {
    GmailConnectionRecord {
        id: row.get("id"),
        tenant_id: row.get("tenant_id"),
        project_id: row.get("project_id"),
        email_address: row.get("email_address"),
        access_token_ref: row.get("access_token_ref"),
        access_token_fingerprint: row.get("access_token_fingerprint"),
        refresh_token_ref: row.get("refresh_token_ref"),
        refresh_token_fingerprint: row.get("refresh_token_fingerprint"),
        token_expires_at: row.get("token_expires_at"),
        allowlist: row.get("allowlist"),
        history_id: row.get("history_id"),
        status: row.get("status"),
        last_polled_at: row.get("last_polled_at"),
        last_error: row.get("last_error"),
        created_at: row.get("created_at"),
    }
}

impl NodeDb {
    /// Record a single-use Gmail connect nonce, bound to one
    /// tenant, one scope and one actor. Short lived (see
    /// [`NodeDb::consume_gmail_oauth_state`]).
    pub async fn create_gmail_oauth_state(
        &self,
        state: &str,
        tenant_id: Uuid,
        project_id: Option<Uuid>,
        actor_email: &str,
        pkce_verifier: &str,
        ttl_seconds: i64,
    ) -> Result<(), sqlx::Error> {
        sqlx::query(
            "INSERT INTO fiat_mail_oauth_states (state, tenant_id, project_id, actor_email, pkce_verifier, expires_at)
             VALUES ($1, $2, $3, $4, $5, now() + make_interval(secs => $6))",
        )
        .bind(state)
        .bind(tenant_id)
        .bind(project_id)
        .bind(actor_email)
        .bind(pkce_verifier)
        .bind(ttl_seconds)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Consume a connect nonce exactly once. Returns the bound
    /// tenant, scope, actor and PKCE verifier only when the
    /// row existed and had not expired; the row is deleted
    /// either way, so a replayed callback can never consume
    /// it twice.
    pub async fn consume_gmail_oauth_state(
        &self,
        state: &str,
    ) -> Result<Option<(Uuid, Option<Uuid>, String, String)>, sqlx::Error> {
        let row = sqlx::query(
            "DELETE FROM fiat_mail_oauth_states
             WHERE state = $1 AND expires_at > now()
             RETURNING tenant_id, project_id, actor_email, pkce_verifier",
        )
        .bind(state)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map(|r| {
            (
                r.get("tenant_id"),
                r.get("project_id"),
                r.get("actor_email"),
                r.get("pkce_verifier"),
            )
        }))
    }

    /// Insert or replace the connection for one (tenant,
    /// scope) after a successful token grant. The connection
    /// keeps its id across reconnects. A `None` refresh
    /// reference keeps the stored one (a grant that issues no
    /// new refresh token must not wipe the old). The poll
    /// watermark resets: a fresh grant re-reads from the
    /// reconnect point, never from a stale history position.
    #[allow(clippy::too_many_arguments)]
    pub async fn upsert_gmail_connection(
        &self,
        tenant_id: Uuid,
        project_id: Option<Uuid>,
        email_address: &str,
        access_ref: &str,
        access_fingerprint: &str,
        refresh_ref: Option<(&str, &str)>,
        expires_in_seconds: Option<i64>,
    ) -> Result<GmailConnectionRecord, sqlx::Error> {
        let updated = sqlx::query(&format!(
            "UPDATE fiat_mail_connections
             SET email_address = $3,
                 access_token_ref = $4, access_token_fingerprint = $5,
                 refresh_token_ref = COALESCE($6, refresh_token_ref),
                 refresh_token_fingerprint = COALESCE($7, refresh_token_fingerprint),
                 token_expires_at = CASE WHEN $8::bigint IS NULL THEN NULL
                     ELSE now() + make_interval(secs => $8) END,
                 history_id = NULL, status = 'connected', last_error = NULL,
                 updated_at = now()
             WHERE tenant_id = $1 AND project_id IS NOT DISTINCT FROM $2
             RETURNING {CONNECTION_COLUMNS}"
        ))
        .bind(tenant_id)
        .bind(project_id)
        .bind(email_address)
        .bind(access_ref)
        .bind(access_fingerprint)
        .bind(refresh_ref.map(|(reference, _)| reference))
        .bind(refresh_ref.map(|(_, fingerprint)| fingerprint))
        .bind(expires_in_seconds)
        .fetch_optional(&self.pool)
        .await?;
        if let Some(row) = updated {
            return Ok(connection_record(&row));
        }
        let row = sqlx::query(&format!(
            "INSERT INTO fiat_mail_connections
                (id, tenant_id, project_id, email_address, access_token_ref,
                 access_token_fingerprint, refresh_token_ref,
                 refresh_token_fingerprint, token_expires_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8,
                 CASE WHEN $9::bigint IS NULL THEN NULL
                     ELSE now() + make_interval(secs => $9) END)
             RETURNING {CONNECTION_COLUMNS}"
        ))
        .bind(Uuid::new_v4())
        .bind(tenant_id)
        .bind(project_id)
        .bind(email_address)
        .bind(access_ref)
        .bind(access_fingerprint)
        .bind(refresh_ref.map(|(reference, _)| reference))
        .bind(refresh_ref.map(|(_, fingerprint)| fingerprint))
        .bind(expires_in_seconds)
        .fetch_one(&self.pool)
        .await?;
        Ok(connection_record(&row))
    }

    /// The connection for one (tenant, scope), if any.
    pub async fn get_gmail_connection(
        &self,
        tenant_id: Uuid,
        project_id: Option<Uuid>,
    ) -> Result<Option<GmailConnectionRecord>, sqlx::Error> {
        let row = sqlx::query(&format!(
            "SELECT {CONNECTION_COLUMNS} FROM fiat_mail_connections
             WHERE tenant_id = $1 AND project_id IS NOT DISTINCT FROM $2"
        ))
        .bind(tenant_id)
        .bind(project_id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map(|r| connection_record(&r)))
    }

    /// Every connection in one tenant (the operator's own and
    /// his merchants'), for the operator's read-only oversight.
    pub async fn list_gmail_connections(
        &self,
        tenant_id: Uuid,
    ) -> Result<Vec<GmailConnectionRecord>, sqlx::Error> {
        let rows = sqlx::query(&format!(
            "SELECT {CONNECTION_COLUMNS} FROM fiat_mail_connections
             WHERE tenant_id = $1 ORDER BY created_at ASC"
        ))
        .bind(tenant_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.iter().map(connection_record).collect())
    }

    /// Set the poll watermark (Gmail historyId) and clear the
    /// last error after a successful poll or at connect time.
    pub async fn set_gmail_watermark(&self, id: Uuid, history_id: &str) -> Result<(), sqlx::Error> {
        sqlx::query(
            "UPDATE fiat_mail_connections
             SET history_id = $2, last_polled_at = now(), last_error = NULL,
                 updated_at = now()
             WHERE id = $1 AND status = 'connected'",
        )
        .bind(id)
        .bind(history_id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Mark one connection disconnected and drop its token
    /// references and watermark. Returns the row as it was
    /// before the update, so the caller can delete the token
    /// values from the secret provider.
    pub async fn disconnect_gmail_connection(
        &self,
        tenant_id: Uuid,
        project_id: Option<Uuid>,
        id: Uuid,
    ) -> Result<Option<GmailConnectionRecord>, sqlx::Error> {
        let mut tx = self.pool.begin().await?;
        let row = sqlx::query(&format!(
            "SELECT {CONNECTION_COLUMNS} FROM fiat_mail_connections
             WHERE tenant_id = $1 AND project_id IS NOT DISTINCT FROM $2
               AND id = $3 AND status != 'disconnected'
             FOR UPDATE"
        ))
        .bind(tenant_id)
        .bind(project_id)
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?;
        let Some(row) = row else {
            return Ok(None);
        };
        let before = connection_record(&row);
        sqlx::query(
            "UPDATE fiat_mail_connections
             SET status = 'disconnected', access_token_ref = NULL,
                 access_token_fingerprint = NULL, refresh_token_ref = NULL,
                 refresh_token_fingerprint = NULL, token_expires_at = NULL,
                 history_id = NULL, updated_at = now()
             WHERE id = $1",
        )
        .bind(id)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(Some(before))
    }
}
