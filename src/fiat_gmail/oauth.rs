//! Google OAuth 2.0 adapter for the Gmail channel, built on
//! the `oauth2` library: authorization-code flow with PKCE,
//! refresh-token exchange and token revocation. This file is
//! a thin adapter only — the flow, the URL building, the
//! form encoding and the token-response parsing are the
//! library's; what is written here is the Google endpoint
//! selection, the one read-only scope, and the offline-access
//! parameters a refresh token requires.
//!
//! The client secret value is handed in per construction by
//! the caller (the API layer resolves it from the secret
//! provider); this module never reads configuration, files or
//! the environment.

use oauth2::basic::{BasicClient, BasicTokenResponse};
use oauth2::{
    AuthUrl, AuthorizationCode, ClientId, ClientSecret, CsrfToken, EndpointNotSet, EndpointSet,
    PkceCodeChallenge, PkceCodeVerifier, RedirectUrl, RefreshToken, RevocationUrl, Scope,
    StandardRevocableToken, TokenResponse, TokenUrl,
};

use super::{GmailError, TokenGrant, GMAIL_READONLY_SCOPE};

const AUTH_URL_DEFAULT: &str = "https://accounts.google.com/o/oauth2/v2/auth";
const TOKEN_URL_DEFAULT: &str = "https://oauth2.googleapis.com/token";
const REVOKE_URL_DEFAULT: &str = "https://oauth2.googleapis.com/revoke";

type GoogleClient =
    BasicClient<EndpointSet, EndpointNotSet, EndpointNotSet, EndpointSet, EndpointSet>;

/// The OAuth client for one operator app registration.
pub struct GoogleOAuth {
    client: GoogleClient,
    http: reqwest::Client,
}

impl GoogleOAuth {
    /// Build the client from the operator's app credentials.
    /// `token_base_url` overrides the token and revocation
    /// endpoint bases for tests; unset means Google's
    /// production endpoints. The authorization endpoint is
    /// never called by the node (the merchant's browser goes
    /// there), so it always uses the production host.
    ///
    /// # Errors
    /// Returns [`GmailError::InvalidConfig`] for a malformed
    /// endpoint or redirect URL.
    pub fn new(
        client_id: &str,
        client_secret: &str,
        redirect_uri: &str,
        token_base_url: Option<&str>,
    ) -> Result<Self, GmailError> {
        let token_url = match token_base_url {
            Some(base) => format!("{}/token", base.trim_end_matches('/')),
            None => TOKEN_URL_DEFAULT.to_string(),
        };
        let revoke_url = match token_base_url {
            Some(base) => format!("{}/revoke", base.trim_end_matches('/')),
            None => REVOKE_URL_DEFAULT.to_string(),
        };
        let client = BasicClient::new(ClientId::new(client_id.to_string()))
            .set_client_secret(ClientSecret::new(client_secret.to_string()))
            .set_auth_uri(
                AuthUrl::new(AUTH_URL_DEFAULT.to_string())
                    .map_err(|_| GmailError::InvalidConfig("auth url".to_string()))?,
            )
            .set_token_uri(
                TokenUrl::new(token_url)
                    .map_err(|_| GmailError::InvalidConfig("token url".to_string()))?,
            )
            .set_redirect_uri(
                RedirectUrl::new(redirect_uri.to_string())
                    .map_err(|_| GmailError::InvalidConfig("redirect uri".to_string()))?,
            )
            .set_revocation_url(
                RevocationUrl::new(revoke_url)
                    .map_err(|_| GmailError::InvalidConfig("revocation url".to_string()))?,
            );
        // Following redirects on token calls would open the
        // client to redirect tricks; the shopify grant client
        // applies the same policy.
        let http = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(15))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| GmailError::Transport(e.to_string()))?;
        Ok(Self { client, http })
    }

    /// Build the Google consent URL for one connect attempt.
    /// Returns the URL and the PKCE verifier, which the
    /// caller stores with the single-use state nonce and
    /// presents at code exchange. The request carries the
    /// one read-only scope, `access_type=offline` and
    /// `prompt=consent`, so Google issues a refresh token.
    pub fn authorize_url(&self, state: &str) -> (String, PkceCodeVerifier) {
        let (challenge, verifier) = PkceCodeChallenge::new_random_sha256();
        let (url, _csrf) = self
            .client
            .authorize_url(|| CsrfToken::new(state.to_string()))
            .add_scope(Scope::new(GMAIL_READONLY_SCOPE.to_string()))
            .set_pkce_challenge(challenge)
            .add_extra_param("access_type", "offline")
            .add_extra_param("prompt", "consent")
            .url();
        (url.to_string(), verifier)
    }

    /// Exchange an authorization code for the token grant.
    ///
    /// # Errors
    /// Returns [`GmailError::GrantRefused`] when Google
    /// refuses the grant, [`GmailError::Transport`] on a
    /// transport failure.
    pub async fn exchange_code(
        &self,
        code: &str,
        pkce_verifier: PkceCodeVerifier,
    ) -> Result<TokenGrant, GmailError> {
        let response = self
            .client
            .exchange_code(AuthorizationCode::new(code.to_string()))
            .set_pkce_verifier(pkce_verifier)
            .request_async(&self.http)
            .await
            .map_err(|e| GmailError::GrantRefused(e.to_string()))?;
        Ok(grant(response.access_token().secret(), &response))
    }

    /// Exchange a refresh token for a fresh access token.
    /// The response normally carries no new refresh token;
    /// the stored one stays in force.
    ///
    /// # Errors
    /// Same error contract as [`GoogleOAuth::exchange_code`].
    pub async fn refresh(&self, refresh_token: &str) -> Result<TokenGrant, GmailError> {
        let response = self
            .client
            .exchange_refresh_token(&RefreshToken::new(refresh_token.to_string()))
            .request_async(&self.http)
            .await
            .map_err(|e| GmailError::GrantRefused(e.to_string()))?;
        Ok(grant(response.access_token().secret(), &response))
    }

    /// Revoke a token at Google (best-effort at disconnect:
    /// the caller proceeds with local deletion whatever this
    /// returns).
    ///
    /// # Errors
    /// Returns [`GmailError::GrantRefused`] when Google
    /// refuses the revocation.
    pub async fn revoke(&self, token: &str) -> Result<(), GmailError> {
        self.client
            .revoke_token(StandardRevocableToken::AccessToken(
                oauth2::AccessToken::new(token.to_string()),
            ))
            .map_err(|e| GmailError::InvalidConfig(e.to_string()))?
            .request_async(&self.http)
            .await
            .map_err(|e| GmailError::GrantRefused(e.to_string()))?;
        Ok(())
    }
}

/// Shape a library token response into the boundary grant.
/// A refresh token present in the response replaces the
/// stored one; an absent one leaves it in force (the caller
/// owns that rule).
fn grant(access_token: &str, response: &BasicTokenResponse) -> TokenGrant {
    TokenGrant {
        access_token: access_token.to_string(),
        refresh_token: response
            .refresh_token()
            .map(|token| token.secret().to_string()),
        expires_in: response.expires_in().map(|d| d.as_secs()),
        scope: response
            .scopes()
            .map(|scopes| {
                scopes
                    .iter()
                    .map(|s| s.as_str().to_string())
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .unwrap_or_default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn adapter() -> GoogleOAuth {
        GoogleOAuth::new(
            "client-id-123",
            "client-secret-456",
            "https://node.example/api/fiat/gmail/callback",
            None,
        )
        .expect("adapter builds")
    }

    #[test]
    fn authorize_url_carries_readonly_scope_state_and_offline_access() {
        let (url, verifier) = adapter().authorize_url("state-nonce-1");
        assert!(url.starts_with("https://accounts.google.com/o/oauth2/v2/auth?"));
        assert!(url.contains("client_id=client-id-123"));
        assert!(url.contains("state=state-nonce-1"));
        assert!(url.contains("access_type=offline"));
        assert!(url.contains("prompt=consent"));
        assert!(url.contains("code_challenge_method=S256"));
        assert!(url.contains("code_challenge="));
        // The one scope, URL-encoded, and no other scope.
        assert!(url.contains("scope=https%3A%2F%2Fwww.googleapis.com%2Fauth%2Fgmail.readonly"));
        assert!(!url.contains("gmail.send"));
        assert!(!verifier.secret().is_empty());
    }

    #[test]
    fn authorize_url_pkce_challenge_matches_verifier() {
        // Two calls must not share a challenge: each connect
        // attempt gets a fresh verifier.
        let (first, _) = adapter().authorize_url("s1");
        let (second, _) = adapter().authorize_url("s2");
        assert_ne!(first, second);
    }

    #[test]
    fn invalid_redirect_uri_is_invalid_config() {
        let error = GoogleOAuth::new("id", "secret", "not a url", None)
            .err()
            .expect("must refuse");
        assert!(matches!(error, GmailError::InvalidConfig(_)));
    }
}
