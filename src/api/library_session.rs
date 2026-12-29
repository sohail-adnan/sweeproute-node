//! Library session boundary (`sessions` feature, default-off).
//!
//! Composition, exact pins verified against main (axum 0.8, sqlx 0.8):
//! - `axum-login =0.18.0` (MIT): needs tower-sessions ^0.14, axum ^0.8.1.
//!   Provides `AuthUser`/`AuthnBackend`/`AuthSession` login and logout.
//! - `tower-sessions =0.14.0` (MIT), `axum-core` feature only. It has no
//!   sqlx feature; its features are axum-core/memory-store/private/signed.
//! - `tower-sessions-sqlx-store =0.15.0` (MIT), `postgres` feature: the
//!   session store, on sqlx ^0.8. Postgres is the session authority;
//!   sessions are never kept in the memory cache. The store table is
//!   created by migration 0015 with the store's own schema.
//!
//! Scope, stated plainly: this mounts a parallel library-session login
//! (`/api/auth/library-*`) beside the existing HMAC access token plus
//! rotating refresh-family flow, which is unchanged and remains the
//! dashboard path. Authorization stays with Casbin (`crate::rbac`);
//! axum-login identifies the user only and grants nothing by itself.
//! Accounts with TOTP enabled are refused here (generic 401) because
//! this path has no TOTP step; they must use the existing login flow,
//! so enabling this feature can never bypass the second factor.

use std::{
    fmt,
    sync::{Arc, Mutex},
    time::{SystemTime, UNIX_EPOCH},
};

use axum::{
    extract::Json,
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
    Router,
};
use axum_login::{
    AuthManagerLayer, AuthManagerLayerBuilder, AuthSession, AuthUser, AuthnBackend, UserId,
};
use serde::Deserialize;
use serde_json::{json, Value};
use sweeproute_core::ratelimit::RateLimiter;
use tower_sessions::{cookie::SameSite, Expiry, SessionManagerLayer, SessionStore};
use tower_sessions_sqlx_store::PostgresStore;
use uuid::Uuid;

use crate::{
    auth::{sha256_hex, verify_password, SessionClaims},
    db::{NodeDb, UserRow},
    rbac::{authorize_tenant, Action, Resource},
};

use super::NodeState;

/// Inactivity expiry for a library session. Short on purpose: the
/// long-lived path stays the rotating refresh family (30 days).
const SESSION_INACTIVITY_SECS: i64 = 30 * 60;

#[derive(Debug)]
pub struct SessionError(String);

impl fmt::Display for SessionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for SessionError {}

/// The user axum-login carries in the session. `auth_hash` is a digest
/// of the password hash, role and TOTP flag, never the password hash
/// itself; changing any of them invalidates existing sessions because
/// axum-login compares it on every load.
#[derive(Clone)]
pub struct SessionUser {
    pub id: Uuid,
    pub tenant_id: Uuid,
    pub email: String,
    pub role: String,
    pub totp_enabled: bool,
    auth_hash: Vec<u8>,
}

impl fmt::Debug for SessionUser {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SessionUser")
            .field("id", &self.id)
            .field("tenant_id", &self.tenant_id)
            .field("email", &self.email)
            .field("role", &self.role)
            .field("totp_enabled", &self.totp_enabled)
            .field("auth_hash", &"<redacted>")
            .finish()
    }
}

impl SessionUser {
    fn from_row(row: &UserRow) -> Self {
        let digest = sha256_hex(&format!(
            "{}:{}:{}",
            row.password_hash, row.role, row.totp_enabled
        ));
        Self {
            id: row.id,
            tenant_id: row.tenant_id,
            email: row.email.clone(),
            role: row.role.clone(),
            totp_enabled: row.totp_enabled,
            auth_hash: digest.into_bytes(),
        }
    }

    fn summary(&self) -> Value {
        json!({
            "id": self.id,
            "tenantId": self.tenant_id,
            "email": self.email,
            "role": self.role,
            "totpEnabled": self.totp_enabled,
        })
    }
}

impl AuthUser for SessionUser {
    type Id = Uuid;

    fn id(&self) -> Self::Id {
        self.id
    }

    fn session_auth_hash(&self) -> &[u8] {
        &self.auth_hash
    }
}

#[derive(Deserialize)]
pub struct Credentials {
    email: String,
    password: String,
}

impl fmt::Debug for Credentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Credentials")
            .field("email", &self.email)
            .field("password", &"<redacted>")
            .finish()
    }
}

/// Test-only user table. Production always reads Postgres through
/// `NodeDb`; this exists so the real library login/session/logout
/// wiring can be exercised without a database server.
#[cfg(test)]
type TestUsers = Arc<Mutex<std::collections::HashMap<Uuid, (SessionUser, String)>>>;

#[derive(Clone)]
pub struct SessionBackend {
    db: NodeDb,
    limiter: Arc<Mutex<RateLimiter>>,
    #[cfg(test)]
    test_users: Option<TestUsers>,
}

impl SessionBackend {
    fn new(db: NodeDb, limiter: Arc<Mutex<RateLimiter>>) -> Self {
        Self {
            db,
            limiter,
            #[cfg(test)]
            test_users: None,
        }
    }

    async fn lookup_by_email(
        &self,
        email: &str,
    ) -> Result<Option<(SessionUser, String)>, SessionError> {
        #[cfg(test)]
        if let Some(users) = &self.test_users {
            let found = users
                .lock()
                .map_err(|_| SessionError("test user table poisoned".to_string()))?
                .values()
                .find(|(user, _)| user.email.eq_ignore_ascii_case(email))
                .cloned();
            return Ok(found);
        }
        let row = self
            .db
            .find_user_by_email(email)
            .await
            .map_err(|e| SessionError(e.to_string()))?;
        Ok(row.map(|row| {
            let hash = row.password_hash.clone();
            (SessionUser::from_row(&row), hash)
        }))
    }

    async fn lookup_by_id(&self, id: Uuid) -> Result<Option<SessionUser>, SessionError> {
        #[cfg(test)]
        if let Some(users) = &self.test_users {
            let found = users
                .lock()
                .map_err(|_| SessionError("test user table poisoned".to_string()))?
                .get(&id)
                .map(|(user, _)| user.clone());
            return Ok(found);
        }
        let row = self
            .db
            .find_user_by_id(id)
            .await
            .map_err(|e| SessionError(e.to_string()))?;
        Ok(row.as_ref().map(SessionUser::from_row))
    }
}

impl AuthnBackend for SessionBackend {
    type User = SessionUser;
    type Credentials = Credentials;
    type Error = SessionError;

    async fn authenticate(
        &self,
        credentials: Self::Credentials,
    ) -> Result<Option<Self::User>, Self::Error> {
        let Some((user, password_hash)) = self.lookup_by_email(&credentials.email).await? else {
            // OWASP LOW-7: a failed library login is audited too,
            // same pattern as the main login (see account.rs).
            // Skipped in tests, whose backend is an in-memory
            // table with a lazy, unreachable pool.
            #[cfg(not(test))]
            {
                let _ = self
                    .db
                    .write_audit_detached(
                        None,
                        "auth.login.failed",
                        json!({ "email": credentials.email.trim().to_lowercase(), "outcome": "unknown_user", "surface": "library-login" }),
                    )
                    .await;
            }
            return Ok(None);
        };
        // No TOTP step on this path: a TOTP account is refused here
        // even with the right password, never let through on one factor.
        if user.totp_enabled || !verify_password(&credentials.password, &password_hash) {
            #[cfg(not(test))]
            {
                let outcome = if user.totp_enabled {
                    "totp_account_refused"
                } else {
                    "invalid_password"
                };
                let _ = self
                    .db
                    .write_audit(
                        user.tenant_id,
                        Some(user.id),
                        "auth.login.failed",
                        json!({ "email": user.email, "outcome": outcome, "surface": "library-login" }),
                    )
                    .await;
            }
            return Ok(None);
        }
        Ok(Some(user))
    }

    async fn get_user(&self, user_id: &UserId<Self>) -> Result<Option<Self::User>, Self::Error> {
        self.lookup_by_id(*user_id).await
    }
}

type LibraryAuth = AuthSession<SessionBackend>;

fn err(status: StatusCode, msg: &str) -> Response {
    (status, Json(json!({ "error": msg }))).into_response()
}

async fn login(mut auth: LibraryAuth, Json(credentials): Json<Credentials>) -> Response {
    // Same sensitive-auth budget as the existing login path, keyed by
    // account so password guessing against this endpoint is throttled.
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let key = format!(
        "auth:library-login:{}",
        credentials.email.trim().to_ascii_lowercase()
    );
    let allowed = auth
        .backend
        .limiter
        .lock()
        .is_ok_and(|mut limiter| limiter.allow(&key, now));
    if !allowed {
        return err(StatusCode::TOO_MANY_REQUESTS, "rate limit exceeded");
    }
    let user = match auth.authenticate(credentials).await {
        Ok(Some(user)) => user,
        Ok(None) => return err(StatusCode::UNAUTHORIZED, "invalid credentials"),
        Err(_) => return err(StatusCode::INTERNAL_SERVER_ERROR, "login failed"),
    };
    if auth.login(&user).await.is_err() {
        return err(StatusCode::INTERNAL_SERVER_ERROR, "login failed");
    }
    Json(json!({ "user": user.summary() })).into_response()
}

async fn me(auth: LibraryAuth) -> Response {
    let Some(user) = auth.user.clone() else {
        return err(StatusCode::UNAUTHORIZED, "not logged in");
    };
    // Identification is axum-login's job; authorization is Casbin's.
    // This operator surface requires tenant-domain user read.
    let claims = SessionClaims {
        user_id: user.id,
        tenant_id: user.tenant_id,
        email: user.email.clone(),
        role: user.role.clone(),
        exp: 0,
        family_id: None,
    };
    if !authorize_tenant(&auth.backend.db, &claims, Resource::User, Action::Read).await {
        return err(StatusCode::FORBIDDEN, "forbidden");
    }
    Json(json!({ "user": user.summary() })).into_response()
}

async fn logout(mut auth: LibraryAuth) -> Response {
    // Drop the auth data and flush the whole session record, so the
    // cookie the client still holds names nothing on the server.
    let _ = auth.logout().await;
    let _ = auth.session.flush().await;
    Json(json!({ "ok": true })).into_response()
}

/// Routes plus auth layer, applied by `build_router` only while the
/// `sessions` feature is compiled in.
pub(super) fn apply(
    router: Router<Arc<NodeState>>,
    state: &Arc<NodeState>,
) -> Router<Arc<NodeState>> {
    mount(router).layer(auth_layer(state))
}

fn mount(router: Router<Arc<NodeState>>) -> Router<Arc<NodeState>> {
    router
        .route("/api/auth/library-login", post(login))
        .route("/api/auth/library-session", get(me))
        .route("/api/auth/library-logout", post(logout))
}

fn layer_with<Store: SessionStore>(
    backend: SessionBackend,
    store: Store,
    inactivity_secs: i64,
    secure_cookie: bool,
) -> AuthManagerLayer<SessionBackend, Store> {
    let session_layer = SessionManagerLayer::new(store)
        .with_name("sr_library_session")
        .with_http_only(true)
        .with_same_site(SameSite::Strict)
        .with_secure(secure_cookie)
        .with_expiry(Expiry::OnInactivity(time::Duration::seconds(
            inactivity_secs,
        )));
    AuthManagerLayerBuilder::new(backend, session_layer).build()
}

/// Production layer: Postgres store on the node's own pool. The
/// session authority is the database, never a cache or memory store.
pub(super) fn auth_layer(state: &NodeState) -> AuthManagerLayer<SessionBackend, PostgresStore> {
    let backend = SessionBackend::new(
        state.db.clone(),
        Arc::clone(&state.sensitive_auth_rate_limiter),
    );
    layer_with(
        backend,
        PostgresStore::new(state.db.session_pool()),
        SESSION_INACTIVITY_SECS,
        crate::config::settings().cookie_secure(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        body::Body,
        http::{header, Request},
    };
    use tower::ServiceExt;
    use tower_sessions::MemoryStore;

    fn test_user(email: &str, role: &str, totp_enabled: bool) -> (SessionUser, String) {
        let password_hash =
            crate::auth::hash_password("correct-horse-battery").expect("hash test password");
        let row = UserRow {
            id: Uuid::new_v4(),
            tenant_id: Uuid::new_v4(),
            email: email.to_string(),
            password_hash: password_hash.clone(),
            role: role.to_string(),
            totp_secret_ref: None,
            totp_secret_fingerprint: None,
            totp_pending_secret_ref: None,
            totp_pending_secret_fingerprint: None,
            totp_pending_expires_at: None,
            totp_enabled,
            last_totp_step: 0,
        };
        (SessionUser::from_row(&row), password_hash)
    }

    fn test_router(users: TestUsers, inactivity_secs: i64) -> Router {
        let backend = SessionBackend {
            db: NodeDb::connect_lazy("postgres://test:test@127.0.0.1/sweeproute")
                .expect("lazy test pool"),
            limiter: Arc::new(Mutex::new(RateLimiter::new(50, 60))),
            test_users: Some(users),
        };
        Router::new()
            .route("/api/auth/library-login", post(login))
            .route("/api/auth/library-session", get(me))
            .route("/api/auth/library-logout", post(logout))
            .layer(layer_with(
                backend,
                MemoryStore::default(),
                inactivity_secs,
                false,
            ))
    }

    async fn call(
        app: &Router,
        method: &str,
        path: &str,
        cookie: Option<&str>,
        body: Option<String>,
    ) -> (StatusCode, Option<String>) {
        let mut builder = Request::builder().method(method).uri(path);
        if let Some(cookie) = cookie {
            builder = builder.header(header::COOKIE, cookie);
        }
        let request = match body {
            Some(body) => builder
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(body))
                .expect("request"),
            None => builder.body(Body::empty()).expect("request"),
        };
        let response = app.clone().oneshot(request).await.expect("response");
        let status = response.status();
        let set_cookie = response
            .headers()
            .get(header::SET_COOKIE)
            .and_then(|value| value.to_str().ok())
            .map(str::to_string);
        (status, set_cookie)
    }

    fn cookie_pair(set_cookie: &str) -> String {
        set_cookie
            .split(';')
            .next()
            .expect("cookie pair")
            .trim()
            .to_string()
    }

    fn login_body(email: &str, password: &str) -> String {
        format!("{{\"email\":\"{email}\",\"password\":\"{password}\"}}")
    }

    #[tokio::test]
    async fn login_session_logout_roundtrip() {
        let (user, hash) = test_user("root@example.com", "root", false);
        let users: TestUsers =
            Arc::new(Mutex::new([(user.id, (user, hash))].into_iter().collect()));
        let app = test_router(users, SESSION_INACTIVITY_SECS);

        // Wrong password and no cookie are both refused.
        let (status, _) = call(
            &app,
            "POST",
            "/api/auth/library-login",
            None,
            Some(login_body("root@example.com", "wrong")),
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        let (status, _) = call(&app, "GET", "/api/auth/library-session", None, None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);

        let (status, set_cookie) = call(
            &app,
            "POST",
            "/api/auth/library-login",
            None,
            Some(login_body("root@example.com", "correct-horse-battery")),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let set_cookie = set_cookie.expect("session cookie set");
        assert!(
            set_cookie.starts_with("sr_library_session="),
            "{set_cookie}"
        );
        assert!(set_cookie.contains("HttpOnly"), "{set_cookie}");
        assert!(set_cookie.contains("SameSite=Strict"), "{set_cookie}");
        let cookie = cookie_pair(&set_cookie);

        let (status, _) = call(
            &app,
            "GET",
            "/api/auth/library-session",
            Some(&cookie),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);

        let (status, _) = call(
            &app,
            "POST",
            "/api/auth/library-logout",
            Some(&cookie),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        // The flushed record means the old cookie no longer logs in.
        let (status, _) = call(
            &app,
            "GET",
            "/api/auth/library-session",
            Some(&cookie),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn session_expires_on_inactivity() {
        let (user, hash) = test_user("root@example.com", "root", false);
        let users: TestUsers =
            Arc::new(Mutex::new([(user.id, (user, hash))].into_iter().collect()));
        let app = test_router(users, 1);
        let (status, set_cookie) = call(
            &app,
            "POST",
            "/api/auth/library-login",
            None,
            Some(login_body("root@example.com", "correct-horse-battery")),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let cookie = cookie_pair(&set_cookie.expect("session cookie set"));
        tokio::time::sleep(std::time::Duration::from_millis(1_200)).await;
        let (status, _) = call(
            &app,
            "GET",
            "/api/auth/library-session",
            Some(&cookie),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn totp_account_and_password_change_are_refused() {
        // TOTP enabled: right password still refused on this path.
        let (totp_user, totp_hash) = test_user("totp@example.com", "root", true);
        let (user, hash) = test_user("root@example.com", "root", false);
        let user_id = user.id;
        let users: TestUsers = Arc::new(Mutex::new(
            [
                (totp_user.id, (totp_user, totp_hash)),
                (user_id, (user, hash)),
            ]
            .into_iter()
            .collect(),
        ));
        let app = test_router(Arc::clone(&users), SESSION_INACTIVITY_SECS);
        let (status, _) = call(
            &app,
            "POST",
            "/api/auth/library-login",
            None,
            Some(login_body("totp@example.com", "correct-horse-battery")),
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);

        // Password change rotates the auth hash: the live session dies.
        let (status, set_cookie) = call(
            &app,
            "POST",
            "/api/auth/library-login",
            None,
            Some(login_body("root@example.com", "correct-horse-battery")),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let cookie = cookie_pair(&set_cookie.expect("session cookie set"));
        {
            let mut table = users.lock().expect("test users");
            let (stored, _) = table.get_mut(&user_id).expect("stored user");
            stored.auth_hash = b"rotated".to_vec();
        }
        let (status, _) = call(
            &app,
            "GET",
            "/api/auth/library-session",
            Some(&cookie),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn casbin_denies_project_role_on_operator_surface() {
        // A merchant-scoped role can identify itself but Casbin denies
        // tenant-domain user read: login alone grants nothing.
        let (user, hash) = test_user("viewer@example.com", "viewer", false);
        let users: TestUsers =
            Arc::new(Mutex::new([(user.id, (user, hash))].into_iter().collect()));
        let app = test_router(users, SESSION_INACTIVITY_SECS);
        let (status, set_cookie) = call(
            &app,
            "POST",
            "/api/auth/library-login",
            None,
            Some(login_body("viewer@example.com", "correct-horse-battery")),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let cookie = cookie_pair(&set_cookie.expect("session cookie set"));
        let (status, _) = call(
            &app,
            "GET",
            "/api/auth/library-session",
            Some(&cookie),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
    }
}
