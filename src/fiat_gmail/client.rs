//! Gmail API client (reqwest + serde models) for the Gmail
//! channel, behind the [`MailAlertSource`] trait: a future
//! Outlook adapter implements the same trait without touching
//! polling, trust or matching code (the design's one-trait
//! rule).
//!
//! Every call carries the connection's access token as a
//! bearer credential. Token values pass through this module
//! and are never logged, stored or returned by it.

use serde::Deserialize;

use super::GmailError;

/// One page of message ids from a restricted list query.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessagePage {
    pub message_ids: Vec<String>,
    pub next_page_token: Option<String>,
}

/// The mail-alert source the poller reads through: profile
/// (for the watermark), restricted message listing (the query
/// carries the sender allowlist, so the full mailbox is never
/// listed) and single-message raw fetch.
pub trait MailAlertSource: Send + Sync {
    /// The connected mailbox's profile (watermark source).
    fn profile(
        &self,
        access_token: &str,
    ) -> impl std::future::Future<Output = Result<GmailProfile, GmailError>> + Send;

    /// List message ids matching `query` (one page).
    fn list_message_ids(
        &self,
        access_token: &str,
        query: &str,
        page_token: Option<&str>,
    ) -> impl std::future::Future<Output = Result<MessagePage, GmailError>> + Send;

    /// Fetch one message's full RFC 822 bytes (`format=raw`).
    fn get_raw_message(
        &self,
        access_token: &str,
        message_id: &str,
    ) -> impl std::future::Future<Output = Result<Vec<u8>, GmailError>> + Send;
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ListResponse {
    #[serde(default)]
    messages: Vec<MessageRef>,
    next_page_token: Option<String>,
}

#[derive(Debug, Deserialize)]
struct MessageRef {
    id: String,
}

#[derive(Debug, Deserialize)]
struct RawMessageResponse {
    raw: String,
}

/// The connected mailbox's profile facts the connect flow
/// records: which address was connected (shown back to the
/// merchant so he can confirm he connected the right
/// account) and the historyId watermark polling starts from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GmailProfile {
    pub email_address: String,
    pub history_id: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProfileResponse {
    email_address: String,
    history_id: serde_json::Value,
}

/// A Gmail API client bound to one API base.
pub struct GmailClient {
    http: reqwest::Client,
    base: String,
}

impl GmailClient {
    /// Build a client for one API base (production:
    /// `https://gmail.googleapis.com`; tests override it).
    ///
    /// # Errors
    /// Returns [`GmailError::Transport`] when the HTTP client
    /// cannot be built.
    pub fn new(api_base: &str) -> Result<Self, GmailError> {
        let http = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(15))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| GmailError::Transport(e.to_string()))?;
        Ok(Self {
            http,
            base: api_base.trim_end_matches('/').to_string(),
        })
    }

    /// `GET /gmail/v1/users/me/profile` for the token's
    /// mailbox.
    ///
    /// # Errors
    /// Returns [`GmailError::ApiStatus`] for a non-success
    /// status, [`GmailError::Transport`] on a transport
    /// failure and [`GmailError::BadResponse`] for a body
    /// that does not have the documented shape.
    pub async fn profile(&self, access_token: &str) -> Result<GmailProfile, GmailError> {
        let response = self
            .http
            .get(format!("{}/gmail/v1/users/me/profile", self.base))
            .bearer_auth(access_token)
            .send()
            .await
            .map_err(|e| GmailError::Transport(e.to_string()))?;
        if !response.status().is_success() {
            return Err(GmailError::ApiStatus(response.status().as_u16()));
        }
        let body = response
            .bytes()
            .await
            .map_err(|e| GmailError::Transport(e.to_string()))?;
        let parsed: ProfileResponse =
            serde_json::from_slice(&body).map_err(|e| GmailError::BadResponse(e.to_string()))?;
        // Gmail reports historyId as a JSON number in the
        // profile response and as a string in message
        // resources; normalise to the string form the
        // watermark column stores.
        let history_id = match &parsed.history_id {
            serde_json::Value::String(text) => text.clone(),
            serde_json::Value::Number(number) => number.to_string(),
            _ => {
                return Err(GmailError::BadResponse(
                    "profile historyId missing".to_string(),
                ))
            }
        };
        Ok(GmailProfile {
            email_address: parsed.email_address,
            history_id,
        })
    }

    /// `GET /gmail/v1/users/me/messages` with a restricted
    /// query (the poller builds it from the sender allowlist;
    /// the full mailbox is never listed).
    async fn list_ids(
        &self,
        access_token: &str,
        query: &str,
        page_token: Option<&str>,
    ) -> Result<MessagePage, GmailError> {
        let mut request = self
            .http
            .get(format!("{}/gmail/v1/users/me/messages", self.base))
            .bearer_auth(access_token)
            .query(&[("q", query), ("maxResults", "100")]);
        if let Some(token) = page_token {
            request = request.query(&[("pageToken", token)]);
        }
        let response = request
            .send()
            .await
            .map_err(|e| GmailError::Transport(e.to_string()))?;
        if !response.status().is_success() {
            return Err(GmailError::ApiStatus(response.status().as_u16()));
        }
        let body = response
            .bytes()
            .await
            .map_err(|e| GmailError::Transport(e.to_string()))?;
        let parsed: ListResponse =
            serde_json::from_slice(&body).map_err(|e| GmailError::BadResponse(e.to_string()))?;
        Ok(MessagePage {
            message_ids: parsed.messages.into_iter().map(|m| m.id).collect(),
            next_page_token: parsed.next_page_token,
        })
    }

    /// `GET /gmail/v1/users/me/messages/{id}?format=raw`,
    /// base64url-decoded to the RFC 822 bytes.
    async fn raw_message(
        &self,
        access_token: &str,
        message_id: &str,
    ) -> Result<Vec<u8>, GmailError> {
        let response = self
            .http
            .get(format!(
                "{}/gmail/v1/users/me/messages/{}",
                self.base, message_id
            ))
            .query(&[("format", "raw")])
            .bearer_auth(access_token)
            .send()
            .await
            .map_err(|e| GmailError::Transport(e.to_string()))?;
        if !response.status().is_success() {
            return Err(GmailError::ApiStatus(response.status().as_u16()));
        }
        let body = response
            .bytes()
            .await
            .map_err(|e| GmailError::Transport(e.to_string()))?;
        let parsed: RawMessageResponse =
            serde_json::from_slice(&body).map_err(|e| GmailError::BadResponse(e.to_string()))?;
        let unpadded = parsed.raw.trim_end_matches('=');
        base64::Engine::decode(&base64::engine::general_purpose::URL_SAFE_NO_PAD, unpadded)
            .map_err(|e| GmailError::BadResponse(e.to_string()))
    }
}

impl MailAlertSource for GmailClient {
    async fn profile(&self, access_token: &str) -> Result<GmailProfile, GmailError> {
        self.profile(access_token).await
    }

    async fn list_message_ids(
        &self,
        access_token: &str,
        query: &str,
        page_token: Option<&str>,
    ) -> Result<MessagePage, GmailError> {
        self.list_ids(access_token, query, page_token).await
    }

    async fn get_raw_message(
        &self,
        access_token: &str,
        message_id: &str,
    ) -> Result<Vec<u8>, GmailError> {
        self.raw_message(access_token, message_id).await
    }
}
