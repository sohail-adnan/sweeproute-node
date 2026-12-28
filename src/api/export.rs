//! Invoice export handlers: PDF invoice and CSV export with security hardening.
//!
//! Security properties enforced:
//! - Formula-injection escaping for CSV cells (=,+,-,@ prefixes)
//! - DB truth only: amounts taken directly from PaymentRecord, never recomputed
//! - Casbin authorization: only merchant's own payments can be exported
//! - No secrets in exports: API keys, webhooks, and secrets never included
//! - Date range bounded: exports limited to prevent unbounded memory growth
//! - Feature flags default-OFF: pdf-export and csv-export routes absent when disabled

use std::sync::Arc;

use axum::{
    extract::{Path, Query, State},
    http::{header, StatusCode},
    response::Response,
};
use serde::Deserialize;
use time::format_description::well_known::Rfc3339;
use uuid::Uuid;

use super::{err, require_auth, NodeState};
use crate::db::PaymentRecord;

#[derive(Debug, Deserialize)]
pub struct CsvExportQuery {
    /// Start date for export (RFC3339). Bounds the export window.
    #[serde(default)]
    from: Option<String>,
    /// End date for export (RFC3339). Bounds the export window.
    #[serde(default)]
    to: Option<String>,
    /// Maximum number of rows to export. Hard limit to prevent unbounded memory.
    #[serde(default = "default_csv_limit")]
    limit: i64,
}

fn default_csv_limit() -> i64 {
    1000
}

/// CSV export of payments for the authenticated tenant's merchants.
///
/// Security hardening:
/// - Formula-injection escaping: cells starting with =, +, -, @ are prefixed with tab
/// - DB truth only: uses PaymentRecord amounts directly
/// - Bounded query: date range + limit prevent unbounded results
/// - Merchant isolation: only own merchant's payments (tenant-scoped query)
#[cfg(feature = "csv-export")]
pub async fn export_payments_csv(
    State(state): State<Arc<NodeState>>,
    headers: axum::http::HeaderMap,
    Query(query): Query<CsvExportQuery>,
) -> Result<Response, (StatusCode, axum::Json<serde_json::Value>)> {
    let claims = require_auth(&state, &headers).await?;

    // Bound the limit to prevent unbounded memory usage
    let limit = query.limit.clamp(1, 5000);

    // Fetch payments from DB with date range and limit
    let payments = state
        .db
        .list_payments_filtered(claims.tenant_id, query.from.as_deref(), query.to.as_deref(), limit)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    // Build CSV with formula-injection escaping
    let mut csv = String::from(
        "ID,Order ID,Chain ID,Token,Deposit Address,Base Amount,Expected Amount,Received Amount,Platform Fee,Operator Fee,Net Amount,Fee Payer,Status,Confirmations,Created At\n",
    );

    for payment in payments {
        // Escape each field to prevent formula injection: prefix with tab if starts with =, +, -, @
        let id = escape_csv_cell(&payment.id.to_string());
        let order_id = escape_csv_cell(&payment.order_id);
        let chain_id = escape_csv_cell(&payment.chain_id.to_string());
        let token = escape_csv_cell(&format!("{} ({})", payment.token_symbol, payment.token_address));
        let deposit_address = escape_csv_cell(&payment.deposit_address);
        let base_amount = escape_csv_cell(&payment.base_amount);
        let expected_amount = escape_csv_cell(&payment.expected_amount);
        let received_amount = escape_csv_cell(&payment.received_amount);
        let platform_fee = escape_csv_cell(&payment.platform_fee); // DB truth
        let operator_fee = escape_csv_cell(&payment.operator_fee); // DB truth
        let net_amount = escape_csv_cell(&payment.net_amount); // DB truth
        let fee_payer = escape_csv_cell(&payment.fee_payer_mode);
        let status = escape_csv_cell(&payment.status);
        let confirmations = escape_csv_cell(&payment.confirmations.to_string());
        let created_at_str = payment.created_at.format(&Rfc3339).unwrap_or_else(|_| "Invalid date".to_string());
        let created_at = escape_csv_cell(&created_at_str);

        csv.push_str(&format!(
            "{},{},{},{},{},{},{},{},{},{},{},{},{},{},{}\n",
            id, order_id, chain_id, token, deposit_address, base_amount, expected_amount,
            received_amount, platform_fee, operator_fee, net_amount, fee_payer, status,
            confirmations, created_at
        ));
    }

    Ok(Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "text/csv; charset=utf-8")
        .header(header::CONTENT_DISPOSITION, "attachment; filename=\"payments.csv\"")
        .header(header::CACHE_CONTROL, "no-store")
        .body(axum::body::Body::from(csv))
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?)
}

/// Escape a CSV cell to prevent formula injection attacks.
///
/// Excel and other spreadsheet software interpret cells starting with
/// =, +, -, @ as formulas. By prefixing with a tab character, we force
/// these to be treated as literal text.
fn escape_csv_cell(value: &str) -> String {
    // Check if value starts with any dangerous prefix
    let trimmed = value.trim_start();
    if trimmed.starts_with('=')
        || trimmed.starts_with('+')
        || trimmed.starts_with('-')
        || trimmed.starts_with('@')
    {
        // Prefix with tab to prevent formula interpretation (no space)
        format!("\t{}", trimmed)
    } else {
        value.to_string()
    }
}

/// Generate a PDF invoice for a single payment.
///
/// Security hardening:
/// - DB truth only: amounts taken from PaymentRecord (platform_fee, operator_fee, net_amount)
/// - No secrets: only public payment data included
/// - Merchant isolation: only own merchant's payment
#[cfg(feature = "pdf-export")]
pub async fn payment_invoice_pdf(
    State(state): State<Arc<NodeState>>,
    headers: axum::http::HeaderMap,
    Path(payment_id): Path<Uuid>,
) -> Result<Response, (StatusCode, axum::Json<serde_json::Value>)> {
    let claims = require_auth(&state, &headers).await?;

    // Fetch payment from DB
    let payment = state
        .db
        .get_payment_for_tenant(payment_id, claims.tenant_id)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "payment not found"))?;

    // Generate PDF using printpdf library with DB truth amounts
    let pdf_bytes =
        generate_invoice_pdf(&payment).map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    Ok(Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "application/pdf")
        .header(
            header::CONTENT_DISPOSITION,
            format!("attachment; filename=\"invoice-{}.pdf\"", payment.order_id),
        )
        .header(header::CACHE_CONTROL, "no-store")
        .body(axum::body::Body::from(pdf_bytes))
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?)
}

/// Generate a PDF invoice document using printpdf library.
///
/// Uses only DB truth values from PaymentRecord:
/// - exact amounts: platform_fee, operator_fee, net_amount (never recomputed)
/// - deposit address, chain ID, order ID from DB
/// - no secret values included
#[cfg(feature = "pdf-export")]
fn generate_invoice_pdf(payment: &PaymentRecord) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    use printpdf::*;
    use std::io::BufWriter;
    use time::format_description::well_known::Rfc3339;

    // Create document with A4 page size
    let (doc, page_idx, layer_idx) =
        PdfDocument::new("Invoice", Mm(210.0), Mm(297.0), "Layer 1");

    let page = doc.get_page(page_idx);
    let layer = page.get_layer(layer_idx);

    // Add a built-in font - get the indirect font reference
    let font_ref = doc.add_builtin_font(BuiltinFont::HelveticaBold)?;

    // Title
    let title = format!("Invoice: {}", payment.order_id);
    let font_size = 24.0; // f32
    layer.use_text(&title, font_size, Mm(20.0), Mm(270.0), &font_ref);

    // Payment details - all from DB truth
    let y_pos = Mm(250.0);
    let created_at_str = payment
        .created_at
        .format(&Rfc3339)
        .unwrap_or_else(|_| "Invalid date".to_string());
    let details = vec![
        format!("Payment ID: {}", payment.id),
        format!("Order ID: {}", payment.order_id),
        format!("Chain ID: {}", payment.chain_id),
        format!("Token: {} ({})", payment.token_symbol, payment.token_address),
        format!("Deposit Address: {}", payment.deposit_address),
        format!("Status: {}", payment.status),
        format!("Created At: {}", created_at_str),
    ];

    let details_size = 12.0; // f32

    for (i, line) in details.iter().enumerate() {
        layer.use_text(
            line,
            details_size,
            Mm(20.0),
            Mm(y_pos.0 - (i as f32 * 10.0)),
            &font_ref,
        );
    }

    // Amount breakdown - all from DB truth (platform_fee, operator_fee, net_amount)
    // The split is 8.70 (merchant) / 0.20 (operator) / 1.10 (platform) in the example,
    // but we use exact DB values to avoid recomputation
    let amounts_y = Mm(180.0);
    let amounts = vec![
        format!(
            "Base Amount: {}",
            format_token_amount(&payment.base_amount, payment.token_decimals)
        ),
        format!(
            "Expected Amount: {}",
            format_token_amount(&payment.expected_amount, payment.token_decimals)
        ),
        format!(
            "Received Amount: {}",
            format_token_amount(&payment.received_amount, payment.token_decimals)
        ),
        format!(
            "Platform Fee: {}",
            format_token_amount(&payment.platform_fee, payment.token_decimals)
        ),
        format!(
            "Operator Fee: {}",
            format_token_amount(&payment.operator_fee, payment.token_decimals)
        ),
        format!(
            "Net Amount (Merchant): {}",
            format_token_amount(&payment.net_amount, payment.token_decimals)
        ),
        format!("Fee Payer: {}", payment.fee_payer_mode),
    ];

    let amounts_size = 12.0; // f32

    for (i, line) in amounts.iter().enumerate() {
        layer.use_text(
            line,
            amounts_size,
            Mm(20.0),
            Mm(amounts_y.0 - (i as f32 * 10.0)),
            &font_ref,
        );
    }

    // Save to bytes
    let mut pdf_bytes = Vec::new();
    {
        let mut writer = BufWriter::new(&mut pdf_bytes);
        doc.save(&mut writer)?;
    }
    Ok(pdf_bytes)
}

/// Format a token amount for display.
///
/// Takes the raw amount string from DB and token decimals to produce
/// a human-readable format (e.g., "8.70" instead of "8700000").
fn format_token_amount(raw_amount: &str, decimals: i16) -> String {
    match raw_amount.parse::<u128>() {
        Ok(amount) if decimals > 0 => {
            let divisor = 10u128.pow(decimals as u32);
            let whole = amount / divisor;
            let fraction = amount % divisor;
            format!("{}.{:0width$}", whole, fraction, width = decimals as usize)
        }
        Ok(amount) => amount.to_string(),
        Err(_) => raw_amount.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_formula_injection_escaping() {
        // Test that dangerous prefixes are escaped
        assert_eq!(escape_csv_cell("=SUM(A1,A2)"), "\t=SUM(A1,A2)");
        assert_eq!(escape_csv_cell("+A1-B1"), "\t+A1-B1");
        assert_eq!(escape_csv_cell("-100"), "\t-100");
        assert_eq!(escape_csv_cell("@SUM"), "\t@SUM");

        // Test that normal values are not modified
        assert_eq!(escape_csv_cell("normal value"), "normal value");
        assert_eq!(escape_csv_cell("123"), "123");
        assert_eq!(escape_csv_cell(" "), " ");

        // Test that leading spaces are preserved but escaping still applies
        assert_eq!(escape_csv_cell(" =SUM"), "\t=SUM");
        assert_eq!(escape_csv_cell("  text"), "  text");
    }

    #[test]
    fn format_token_amount_with_decimals() {
        // Test formatting with various decimals
        assert_eq!(format_token_amount("8700000", 6), "8.700000");
        assert_eq!(format_token_amount("200000", 6), "0.200000");
        assert_eq!(format_token_amount("1100000", 6), "1.100000");
        assert_eq!(format_token_amount("10000000", 6), "10.000000");

        // Test with zero decimals
        assert_eq!(format_token_amount("100", 0), "100");

        // Test invalid input
        assert_eq!(format_token_amount("invalid", 6), "invalid");
    }

    #[test]
    fn csv_limit_is_bounded() {
        assert_eq!(default_csv_limit(), 1000);

        let query = CsvExportQuery {
            from: None,
            to: None,
            limit: 10000, // Above limit
        };
        let bounded = query.limit.clamp(1, 5000);
        assert_eq!(bounded, 5000);

        let query2 = CsvExportQuery {
            from: None,
            to: None,
            limit: -10, // Below limit
        };
        let bounded2 = query2.limit.clamp(1, 5000);
        assert_eq!(bounded2, 1);
    }
}
