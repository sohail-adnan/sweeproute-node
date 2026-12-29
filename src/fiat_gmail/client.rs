//! Gmail API client (reqwest + serde models) for the Gmail
//! channel. G1 carries only the profile call the connect flow
//! needs; the polling packet adds the message list/get and
//! history calls behind the `MailAlertSource` trait in this
//! same adapter shape.
//!
//! Every call carries the connection's access token as a
//! bearer credential. Token values pass through this module
//! and are never logged, stored or returned by it.

use serde::Deserialize;

use super::GmailError;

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
}
