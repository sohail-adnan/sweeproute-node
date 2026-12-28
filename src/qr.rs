//! Server-rendered checkout QR codes using the native `qrcode` Rust crate (issue #67, C17.E1).
//! Replaces the hand-rolled client-side `web/qr.js` encoder with zero extra runtime dependencies.

use qrcode::{render::svg, EcLevel, QrCode};
#[cfg(test)]
use sweeproute_core::constants::pinned_token_for_chain;
use sweeproute_core::evm::parse_address;
use time::OffsetDateTime;

use crate::db::PaymentRecord;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QrMode {
    Uri,
    Address,
}

impl QrMode {
    pub fn from_query(raw: Option<&str>) -> Self {
        match raw.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
            Some("address") => Self::Address,
            _ => Self::Uri,
        }
    }
}

/// Exact remaining amount due (expected minus received, saturating at
/// zero); invalid persisted amounts are an error, never a guessed zero.
pub fn remaining_amount(expected: &str, received: &str) -> Result<u128, String> {
    parse_remaining_amount(expected, received)
}

fn parse_remaining_amount(expected: &str, received: &str) -> Result<u128, String> {
    let exp = expected
        .trim()
        .parse::<u128>()
        .map_err(|_| "invalid expected amount".to_string())?;
    let rec = received
        .trim()
        .parse::<u128>()
        .map_err(|_| "invalid received amount".to_string())?;
    Ok(exp.saturating_sub(rec))
}

/// Returns true only when the payment is open, unexpired, and has positive remaining balance.
pub fn is_payment_payable(payment: &PaymentRecord, now: OffsetDateTime) -> bool {
    let st = payment.status.trim().to_ascii_lowercase();
    if matches!(
        st.as_str(),
        "complete"
            | "confirmed"
            | "swept"
            | "expired"
            | "cancelled"
            | "closed"
            | "failed"
            | "failed_requeued"
    ) {
        return false;
    }
    if payment.expires_at <= now {
        return false;
    }
    parse_remaining_amount(&payment.expected_amount, &payment.received_amount)
        .is_ok_and(|remaining| remaining > 0)
}

/// Builds the canonical EIP-681 ERC-20 transfer URI for the **remaining** amount due.
#[cfg(test)]
pub fn build_eip681_uri(payment: &PaymentRecord) -> Result<String, String> {
    // Chain IDs are always positive, cast from i64 to u64 is safe
    let chain_id = u64::try_from(payment.chain_id).map_err(|_| "invalid chain id".to_string())?;
    let Some((allowed_token, _, _)) = pinned_token_for_chain(chain_id) else {
        return Err("payment chain or token is not allowlisted".to_string());
    };
    build_eip681_uri_for_allowed_token(payment, allowed_token)
}

/// Builds an EIP-681 URI only after matching the payment to the route-resolved
/// allowlisted token for its chain.
pub fn build_eip681_uri_for_allowed_token(
    payment: &PaymentRecord,
    allowed_token: &str,
) -> Result<String, String> {
    let token = payment.token_address.trim();
    let dep = payment.deposit_address.trim();
    if token.is_empty() || dep.is_empty() || payment.chain_id <= 0 {
        return Err("payment missing token, deposit address, or chain id".to_string());
    }
    parse_address(token).map_err(|_| "invalid payment token address".to_string())?;
    parse_address(dep).map_err(|_| "invalid payment deposit address".to_string())?;
    parse_address(allowed_token).map_err(|_| "invalid allowlisted token address".to_string())?;
    if !token.eq_ignore_ascii_case(allowed_token.trim()) {
        return Err("payment token does not match the allowlisted chain token".to_string());
    }
    let remaining = parse_remaining_amount(&payment.expected_amount, &payment.received_amount)?;
    if remaining == 0 {
        return Err("payment has zero remaining balance".to_string());
    }
    Ok(format!(
        "ethereum:{token}@{}/transfer?address={dep}&uint256={remaining}",
        payment.chain_id
    ))
}

/// Validates chain/token/deposit identity before either QR mode is rendered.
pub fn validate_qr_chain_token(payment: &PaymentRecord, allowed_token: &str) -> Result<(), String> {
    if payment.chain_id <= 0 {
        return Err("invalid payment chain id".to_string());
    }
    parse_address(payment.token_address.trim())
        .map_err(|_| "invalid payment token address".to_string())?;
    parse_address(payment.deposit_address.trim())
        .map_err(|_| "invalid payment deposit address".to_string())?;
    parse_address(allowed_token).map_err(|_| "invalid allowlisted token address".to_string())?;
    if !payment
        .token_address
        .trim()
        .eq_ignore_ascii_case(allowed_token.trim())
    {
        return Err("payment token does not match the allowlisted chain token".to_string());
    }
    Ok(())
}

#[cfg(test)]
fn validate_default_qr_chain_token(payment: &PaymentRecord) -> Result<(), String> {
    if payment.chain_id <= 0 {
        return Err("invalid payment chain id".to_string());
    }
    // Chain IDs are always positive, cast from i64 to u64 is safe
    let chain_id = u64::try_from(payment.chain_id).map_err(|_| "invalid chain id".to_string())?;
    let Some((allowed_token, _, _)) = pinned_token_for_chain(chain_id) else {
        return Err("payment chain or token is not allowlisted".to_string());
    };
    validate_qr_chain_token(payment, allowed_token)
}

fn validate_qr_payability(
    payment: &PaymentRecord,
    now: OffsetDateTime,
) -> Result<(), (QrRenderError, String)> {
    parse_remaining_amount(&payment.expected_amount, &payment.received_amount)
        .map_err(|e| (QrRenderError::InvalidInput, e))?;
    if !is_payment_payable(payment, now) {
        return Err((
            QrRenderError::NotPayable,
            "invoice is closed, expired, or already paid".to_string(),
        ));
    }
    Ok(())
}

fn render_payload(payload: &str) -> Result<String, (QrRenderError, String)> {
    // Deterministic render: serve repeats from the memory cache when
    // the cache feature is on. Payload is the public checkout URI /
    // deposit address, never a secret.
    #[cfg(feature = "cache")]
    if let Some(svg) = crate::cache::get(crate::cache::Namespace::QrSvg, payload) {
        if let Ok(svg) = String::from_utf8(svg) {
            return Ok(svg);
        }
    }
    let code =
        QrCode::with_error_correction_level(payload.as_bytes(), EcLevel::M).map_err(|e| {
            (
                QrRenderError::EncodeFailed,
                format!("QR encode failed: {e}"),
            )
        })?;
    let svg = code
        .render::<svg::Color>()
        .min_dimensions(220, 220)
        .quiet_zone(true)
        .dark_color(svg::Color("#000000"))
        .light_color(svg::Color("#ffffff"))
        .build();
    #[cfg(feature = "cache")]
    crate::cache::insert(
        crate::cache::Namespace::QrSvg,
        payload,
        svg.as_bytes().to_vec(),
    );
    Ok(svg)
}

/// Renders an SVG QR code for a payable checkout invoice (default: EIP-681 Pay URI).
#[cfg(test)]
fn render_checkout_qr_svg(
    payment: &PaymentRecord,
    mode: QrMode,
    now: OffsetDateTime,
) -> Result<String, (QrRenderError, String)> {
    validate_default_qr_chain_token(payment).map_err(|e| (QrRenderError::InvalidInput, e))?;
    validate_qr_payability(payment, now)?;
    let payload = match mode {
        QrMode::Uri => build_eip681_uri(payment).map_err(|e| (QrRenderError::InvalidInput, e))?,
        QrMode::Address => {
            let addr = payment.deposit_address.trim();
            if addr.is_empty() {
                return Err((
                    QrRenderError::InvalidInput,
                    "missing deposit address".to_string(),
                ));
            }
            addr.to_string()
        }
    };
    render_payload(&payload)
}

/// Production renderer variant that accepts the route-resolved allowlisted
/// token, including the configured BSC testnet token.
pub fn render_checkout_qr_svg_for_allowed_token(
    payment: &PaymentRecord,
    mode: QrMode,
    now: OffsetDateTime,
    allowed_token: &str,
) -> Result<String, (QrRenderError, String)> {
    validate_qr_chain_token(payment, allowed_token)
        .map_err(|e| (QrRenderError::InvalidInput, e))?;
    validate_qr_payability(payment, now)?;
    let payload = match mode {
        QrMode::Uri => build_eip681_uri_for_allowed_token(payment, allowed_token)
            .map_err(|e| (QrRenderError::InvalidInput, e))?,
        QrMode::Address => payment.deposit_address.trim().to_string(),
    };
    render_payload(&payload)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QrRenderError {
    NotPayable,
    InvalidInput,
    EncodeFailed,
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    fn sample_payment(
        chain_id: i64,
        token: &str,
        expected: &str,
        received: &str,
        status: &str,
    ) -> PaymentRecord {
        PaymentRecord {
            id: Uuid::nil(),
            project_id: Uuid::nil(),
            chain_id,
            token_address: token.to_string(),
            token_symbol: "USDC".to_string(),
            token_decimals: if chain_id == 56 || chain_id == 97 {
                18
            } else {
                6
            },
            deposit_address: "0xA86616aD8A11C4FD7d66FcD2718324C034D4be53".to_string(),
            order_id: "order-1".to_string(),
            base_amount: expected.to_string(),
            expected_amount: expected.to_string(),
            received_amount: received.to_string(),
            platform_fee: "0".to_string(),
            operator_fee: "0".to_string(),
            net_amount: expected.to_string(),
            fee_payer_mode: "merchant".to_string(),
            status: status.to_string(),
            confirmations: 0,
            expires_at: OffsetDateTime::now_utc() + time::Duration::minutes(15),
            created_at: OffsetDateTime::now_utc(),
        }
    }

    /// Independently parses the emitted SVG `<path>` / `<rect>` dark modules into a bitmap
    /// and decodes it back into UTF-8 using `rqrr` (proving the actual HTTP SVG body scans cleanly).
    fn decode_svg_with_rqrr(svg: &str) -> String {
        let vb_start = svg.find("viewBox=\"0 0 ").expect("svg must have viewBox") + 13;
        let vb_end = vb_start + svg[vb_start..].find('"').expect("closing quote");
        let vb_parts: Vec<usize> = svg[vb_start..vb_end]
            .split_whitespace()
            .map(|n| n.parse().expect("numeric viewBox"))
            .collect();
        let grid_w = vb_parts[0];
        let grid_h = vb_parts[1];
        let scale = 4usize;
        let img_w = grid_w * scale;
        let img_h = grid_h * scale;
        let mut pixels = vec![255u8; img_w * img_h];

        // Parse qrcode crate's SVG path commands (`M<x> <y>h1v1h-1z` or `M<x> <y>h<w>v1h-<w>z`)
        let d_start = svg.find("d=\"").expect("svg must contain path data") + 3;
        let d_end = d_start + svg[d_start..].find('"').expect("closing path quote");
        let d = &svg[d_start..d_end];
        for seg in d.split('M').skip(1) {
            let h_pos = seg.find('h').expect("expected h command");
            let coords: Vec<usize> = seg[..h_pos]
                .split([' ', ','])
                .filter(|s| !s.is_empty())
                .map(|s| s.parse().expect("coord"))
                .collect();
            let (x0, y0) = (coords[0], coords[1]);
            let rest = &seg[h_pos + 1..];
            let v_pos = rest.find('v').expect("expected v command");
            let w: usize = rest[..v_pos].parse().expect("width");
            let h_rest = &rest[v_pos + 1..];
            let end_h = h_rest
                .find(|c: char| !c.is_ascii_digit())
                .unwrap_or(h_rest.len());
            let h: usize = h_rest[..end_h].parse().expect("height");
            for dy in 0..h {
                for dx in 0..w {
                    for sy in 0..scale {
                        for sx in 0..scale {
                            let px = (x0 + dx) * scale + sx;
                            let py = (y0 + dy) * scale + sy;
                            if px < img_w && py < img_h {
                                pixels[py * img_w + px] = 0;
                            }
                        }
                    }
                }
            }
        }

        let mut prepared =
            rqrr::PreparedImage::prepare_from_greyscale(img_w, img_h, |x, y| pixels[y * img_w + x]);
        let grids = prepared.detect_grids();
        assert_eq!(grids.len(), 1, "expected exactly 1 QR grid in SVG");
        let (_meta, content) = grids[0].decode().expect("rqrr must decode emitted SVG QR");
        content
    }

    #[test]
    fn test_qrcode_svg_decodes_exact_eip681_and_rejects_closed() {
        let now = OffsetDateTime::now_utc();

        // 1. Default mode MUST be EIP-681 URI (not address-only).
        assert_eq!(QrMode::from_query(None), QrMode::Uri);
        assert_eq!(QrMode::from_query(Some("uri")), QrMode::Uri);
        assert_eq!(QrMode::from_query(Some("address")), QrMode::Address);

        // 2. Base USDC 6-dec unpaid -> exact EIP-681 URI decoded back from SVG.
        let p_unpaid = sample_payment(
            8453,
            "0x833589fCD6eDb6E08f4c7C32D4f71b54bdA02913",
            "50000000",
            "0",
            "pending",
        );
        let svg1 = render_checkout_qr_svg(&p_unpaid, QrMode::Uri, now).unwrap();
        assert!(!svg1.contains("<script"), "SVG must contain no scripts");
        assert_eq!(
            decode_svg_with_rqrr(&svg1),
            "ethereum:0x833589fCD6eDb6E08f4c7C32D4f71b54bdA02913@8453/transfer?address=0xA86616aD8A11C4FD7d66FcD2718324C034D4be53&uint256=50000000"
        );

        // 3. Base USDC partial -> encodes REMAINING (30000000), NEVER full expected (50000000).
        let p_partial = sample_payment(
            8453,
            "0x833589fCD6eDb6E08f4c7C32D4f71b54bdA02913",
            "50000000",
            "20000000",
            "scanning",
        );
        let svg2 = render_checkout_qr_svg(&p_partial, QrMode::Uri, now).unwrap();
        assert_eq!(
            decode_svg_with_rqrr(&svg2),
            "ethereum:0x833589fCD6eDb6E08f4c7C32D4f71b54bdA02913@8453/transfer?address=0xA86616aD8A11C4FD7d66FcD2718324C034D4be53&uint256=30000000"
        );

        // 4. BSC USDT 18-dec partial -> exact 18-dec remaining.
        let p_bsc = sample_payment(
            56,
            "0x55d398326f99059fF775485246999027B3197955",
            "50000000000000000000",
            "12500000000000000000",
            "scanning",
        );
        let svg3 = render_checkout_qr_svg(&p_bsc, QrMode::Uri, now).unwrap();
        assert_eq!(
            decode_svg_with_rqrr(&svg3),
            "ethereum:0x55d398326f99059fF775485246999027B3197955@56/transfer?address=0xA86616aD8A11C4FD7d66FcD2718324C034D4be53&uint256=37500000000000000000"
        );

        // 5. Secondary address-only mode encodes exact deposit address.
        let svg_addr = render_checkout_qr_svg(&p_unpaid, QrMode::Address, now).unwrap();
        assert_eq!(
            decode_svg_with_rqrr(&svg_addr),
            "0xA86616aD8A11C4FD7d66FcD2718324C034D4be53"
        );

        // 6. Closed, expired, cancelled, and paid/overpaid invoices refuse QR rendering.
        for status in [
            "complete",
            "confirmed",
            "swept",
            "expired",
            "cancelled",
            "closed",
            "failed",
            "failed_requeued",
        ] {
            let p_closed = sample_payment(
                8453,
                "0x833589fCD6eDb6E08f4c7C32D4f71b54bdA02913",
                "50000000",
                "0",
                status,
            );
            assert_eq!(
                render_checkout_qr_svg(&p_closed, QrMode::Uri, now)
                    .unwrap_err()
                    .0,
                QrRenderError::NotPayable
            );
        }
        let mut p_exp = p_unpaid.clone();
        p_exp.expires_at = now - time::Duration::seconds(1);
        assert_eq!(
            render_checkout_qr_svg(&p_exp, QrMode::Uri, now)
                .unwrap_err()
                .0,
            QrRenderError::NotPayable
        );
        let p_over = sample_payment(
            8453,
            "0x833589fCD6eDb6E08f4c7C32D4f71b54bdA02913",
            "50000000",
            "50000000",
            "pending",
        );
        assert_eq!(
            render_checkout_qr_svg(&p_over, QrMode::Uri, now)
                .unwrap_err()
                .0,
            QrRenderError::NotPayable
        );
        let p_over = sample_payment(
            8453,
            "0x833589fCD6eDb6E08f4c7C32D4f71b54bdA02913",
            "50000000",
            "60000000",
            "pending",
        );
        assert_eq!(
            render_checkout_qr_svg(&p_over, QrMode::Uri, now)
                .unwrap_err()
                .0,
            QrRenderError::NotPayable
        );
        let p_zero = sample_payment(
            8453,
            "0x833589fCD6eDb6E08f4c7C32D4f71b54bdA02913",
            "50000000",
            "50000000",
            "pending",
        );
        assert_eq!(
            render_checkout_qr_svg(&p_zero, QrMode::Uri, now)
                .unwrap_err()
                .0,
            QrRenderError::NotPayable
        );
    }

    #[test]
    fn test_qr_rejects_wrong_chain_token_and_malformed_amounts() {
        let now = OffsetDateTime::now_utc();
        let mut p = sample_payment(
            8453,
            "0x833589fCD6eDb6E08f4c7C32D4f71b54bdA02913",
            "50000000",
            "20000000",
            "pending",
        );
        p.chain_id = 1;
        assert_eq!(
            render_checkout_qr_svg(&p, QrMode::Uri, now).unwrap_err().0,
            QrRenderError::InvalidInput
        );

        p.chain_id = 8453;
        p.token_address = "0x0000000000000000000000000000000000000001".to_string();
        let allowed = "0x833589fCD6eDb6E08f4c7C32D4f71b54bdA02913";
        assert_eq!(
            render_checkout_qr_svg_for_allowed_token(&p, QrMode::Uri, now, allowed)
                .unwrap_err()
                .0,
            QrRenderError::InvalidInput
        );
        assert_eq!(
            render_checkout_qr_svg_for_allowed_token(&p, QrMode::Address, now, allowed)
                .unwrap_err()
                .0,
            QrRenderError::InvalidInput
        );

        p.token_address = allowed.to_string();
        p.received_amount = "not-a-number".to_string();
        assert_eq!(
            render_checkout_qr_svg_for_allowed_token(&p, QrMode::Uri, now, allowed)
                .unwrap_err()
                .0,
            QrRenderError::InvalidInput
        );
    }
}
