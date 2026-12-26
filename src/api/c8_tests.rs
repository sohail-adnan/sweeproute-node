use super::*;

#[test]
fn c8_empty_ui_confirmation_payload_is_rejected_before_database_access() {
    let request: ConfirmSweepReq = serde_json::from_value(json!({})).unwrap();
    let (status, Json(body)) = required_confirm_tx_hash(&request).unwrap_err();
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(
        body["error"],
        "txHash is required (confirm-without-tx is forbidden)"
    );
}
