use super::*;

#[test]
fn cookie_headers_are_httponly_strict_and_scoped() {
    let session = session_cookie_header("tok123");
    let v = session.to_str().unwrap();
    assert!(v.starts_with("sr_session=tok123; HttpOnly; SameSite=Strict; Path=/;"));
    assert!(v.contains("Max-Age=900"));
    let refresh = refresh_cookie_header("rtok");
    let v = refresh.to_str().unwrap();
    assert!(v.starts_with("sr_refresh=rtok;"));
    assert!(v.contains("Path=/api/auth"));
    assert!(v.contains(&format!("Max-Age={}", 30 * 86_400)));
}

#[test]
fn extract_cookie_finds_named_nonempty_value() {
    let mut headers = HeaderMap::new();
    headers.insert(
        header::COOKIE,
        HeaderValue::from_static("sr_session=abc; sr_refresh=xyz; empty="),
    );
    assert_eq!(extract_cookie(&headers, "sr_session"), Some("abc"));
    assert_eq!(extract_cookie(&headers, "sr_refresh"), Some("xyz"));
    assert_eq!(extract_cookie(&headers, "empty"), None);
    assert_eq!(extract_cookie(&headers, "missing"), None);
    assert_eq!(extract_cookie(&HeaderMap::new(), "sr_session"), None);
}

#[test]
fn presented_refresh_token_prefers_body_then_cookie() {
    let mut headers = HeaderMap::new();
    headers.insert(
        header::COOKIE,
        HeaderValue::from_static("sr_refresh=cookie-tok"),
    );
    let body = Json(RefreshReq {
        refresh_token: Some(" body-tok ".to_string()),
    });
    assert_eq!(
        presented_refresh_token(&headers, Some(&body)).as_deref(),
        Some("body-tok")
    );
    let empty = Json(RefreshReq {
        refresh_token: Some("  ".to_string()),
    });
    assert_eq!(
        presented_refresh_token(&headers, Some(&empty)).as_deref(),
        Some("cookie-tok")
    );
    assert_eq!(
        presented_refresh_token(&headers, None).as_deref(),
        Some("cookie-tok")
    );
    assert_eq!(presented_refresh_token(&HeaderMap::new(), None), None);
}

#[test]
fn auth_response_keeps_refresh_token_cookie_only() {
    let resp = auth_response(StatusCode::OK, json!({"ok": true}), "access1", "refresh1");
    assert_eq!(resp.status(), StatusCode::OK);
    let cookies: Vec<String> = resp
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .map(|v| v.to_str().unwrap().to_string())
        .collect();
    assert_eq!(cookies.len(), 2);
    assert!(cookies.iter().any(|c| c.starts_with("sr_session=access1;")));
    assert!(cookies
        .iter()
        .any(|c| c.starts_with("sr_refresh=refresh1;")));
}

#[test]
fn error_shape_and_defaults() {
    let (status, Json(body)) = err(StatusCode::BAD_REQUEST, "nope");
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body, json!({"error": "nope"}));
    assert_eq!(default_fee_payer(), "merchant_absorbs");
    assert_eq!(default_zero(), "0");
    assert_eq!(default_status(), "planned");
    assert_eq!(default_wait(), 21600);
    assert_eq!(default_rate(), 100);
    assert!(new_refresh_token().starts_with("sr_refresh_"));
}
