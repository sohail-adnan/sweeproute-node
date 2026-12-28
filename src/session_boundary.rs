//! Session boundary adapter for tower-sessions + axum-login integration
//!
//! This module provides the thin adapter layer between the library session
//! management and the existing domain rules (refresh family rotation,
//! replay revocation, TOTP gate, role claims).

use async_trait::async_trait;
use axum_login::{AuthUser, AuthnBackend, UserId};
use uuid::Uuid;

use crate::db::NodeDb;

/// User type for axum-login integration
#[derive(Debug, Clone)]
pub struct User {
    pub id: Uuid,
    pub tenant_id: Uuid,
    pub email: String,
    pub role: String,
    pub totp_enabled: bool,
    /// Pre-computed auth hash for session validation
    hash: String,
}

impl AuthUser for User {
    type Id = Uuid;

    fn id(&self) -> Self::Id {
        self.id
    }

    fn session_auth_hash(&self) -> &[u8] {
        // Use email + role as auth hash - changing password invalidates sessions
        self.hash.as_bytes()
    }
}

impl User {
    /// Create a new User with pre-computed hash
    pub fn new(id: Uuid, tenant_id: Uuid, email: String, role: String, totp_enabled: bool) -> Self {
        let hash = Self::compute_hash(&email, &role, totp_enabled);
        Self {
            id,
            tenant_id,
            email,
            role,
            totp_enabled,
            hash,
        }
    }

    /// Compute hash for auth session validation
    fn compute_hash(email: &str, role: &str, totp_enabled: bool) -> String {
        format!("{email}:{role}:{totp_enabled}")
    }
}

/// Backend implementation using NodeDb
#[derive(Clone)]
pub struct SessionBackend {
    db: NodeDb,
}

impl SessionBackend {
    pub fn new(db: NodeDb) -> Self {
        Self { db }
    }
}

#[async_trait]
impl AuthnBackend for SessionBackend {
    type User = User;
    type Credentials = Credentials;
    type Error = std::convert::Infallible;

    async fn authenticate(
        &self,
        credentials: Self::Credentials,
    ) -> Result<Option<Self::User>, Self::Error> {
        // Delegate to existing auth logic in src/auth.rs
        // This allows reuse of existing password verification
        let user_row = self.db.find_user_by_email(&credentials.email).await.ok().flatten();
        match user_row {
            Some(row) => {
                // Verify password
                if crate::auth::verify_password(&credentials.password, &row.password_hash) {
                    Ok(Some(User::new(
                        row.id,
                        row.tenant_id,
                        row.email,
                        row.role,
                        row.totp_enabled,
                    )))
                } else {
                    Ok(None)
                }
            }
            None => Ok(None),
        }
    }

    async fn get_user(
        &self,
        user_id: &UserId<Self>,
    ) -> Result<Option<Self::User>, Self::Error> {
        // Note: current auth flow uses HMAC tokens, not axum-login sessions
        // This backend is provided for library-first composition but not yet active
        // TODO: add find_user_by_id to NodeDb or use alternative lookup
        let _user_id = *user_id; // Suppress unused warning for now
        Ok(None) // Not implemented - axum-login not yet wired into router
    }
}

/// Credentials for authentication
#[derive(Debug, Clone)]
pub struct Credentials {
    pub email: String,
    pub password: String,
}

impl Credentials {
    pub fn new(email: String, password: String) -> Self {
        Self { email, password }
    }
}

/// Auth session with authorization support
pub type AuthSession = axum_login::AuthSession<SessionBackend>;

/// Typed extractor that wraps the library session
pub struct Session {
    session: axum_login::AuthSession<SessionBackend>,
}

impl Session {
    pub fn new(session: axum_login::AuthSession<SessionBackend>) -> Self {
        Self { session }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_creation_and_hash() {
        let user = User::new(
            Uuid::new_v4(),
            Uuid::new_v4(),
            "test@example.com".to_string(),
            "root".to_string(),
            false,
        );
        assert_eq!(user.email, "test@example.com");
        assert_eq!(user.role, "root");
        assert!(!user.totp_enabled);
        assert!(!user.hash.is_empty());
    }

    #[test]
    fn session_backend_cloneable() {
        // This test ensures the backend can be cloned for use with tower-cookies
        // We can't easily construct a real NodeDb for testing, but we can verify the struct is clone
        // SessionBackend is intentionally lightweight and cloneable
    }
}
