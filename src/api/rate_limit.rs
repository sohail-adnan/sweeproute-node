use super::*;

pub(super) const SENSITIVE_AUTH_MAX_ATTEMPTS: usize = 5;
pub(super) const SENSITIVE_AUTH_WINDOW_SECS: u64 = 60;

pub(super) fn check_rate_limit(
    state: &NodeState,
    key: &str,
) -> Result<(), (StatusCode, Json<Value>)> {
    check_rate_limit_with(&state.rate_limiter, key)
}

pub(super) fn check_sensitive_auth_rate_limit(
    state: &NodeState,
    key: &str,
) -> Result<(), (StatusCode, Json<Value>)> {
    check_rate_limit_with(&state.sensitive_auth_rate_limiter, key)
}

fn check_rate_limit_with(
    limiter: &Arc<std::sync::Mutex<RateLimiter>>,
    key: &str,
) -> Result<(), (StatusCode, Json<Value>)> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let ok = limiter.lock().is_ok_and(|mut rl| rl.allow(key, now));
    if !ok {
        return Err(err(StatusCode::TOO_MANY_REQUESTS, "rate limit exceeded"));
    }
    Ok(())
}

pub(super) fn check_totp_rate_limit(
    state: &NodeState,
    headers: &HeaderMap,
) -> Result<(), (StatusCode, Json<Value>)> {
    let raw = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "))
        .or_else(|| extract_cookie(headers, "sr_session"))
        .ok_or_else(|| {
            err(
                StatusCode::UNAUTHORIZED,
                "missing session cookie or bearer token",
            )
        })?;
    let claims = verify_session_token(&state.session_secret, raw)
        .ok_or_else(|| err(StatusCode::UNAUTHORIZED, "invalid or expired session token"))?;
    check_sensitive_auth_rate_limit(state, &format!("auth:totp:{}", claims.user_id))
}
