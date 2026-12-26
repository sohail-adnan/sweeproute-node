//! Server-rendered checkout QR codes using the native `qrcode` Rust crate (issue #67, C17.E1).
//! Replaces the hand-rolled client-side `web/qr.js` encoder with zero extra runtime dependencies.

use qrcode::{render::svg, EcLevel, QrCode};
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

/// Computes `max(0, expected - received)` using exact `u128` base-unit arithmetic.
pub fn compute_remaining_amount(expected: &str, received: &str) -> u128 {
    let exp = expected.trim().parse::<u128>().unwrap_or(0);
    let rec = received.trim().parse::<u128>().unwrap_or(0);
    exp.saturating_sub(rec)
}

/// Returns true only when the payment is open, unexpired, and has positive remaining balance.
pub fn is_payment_payable(payment: &PaymentRecord, now: OffsetDateTime) -> bool {
    let st = payment.status.trim().to_ascii_lowercase();
    if matches!(
        st.as_str(),
        "complete" | "confirmed" | "swept" | "expired" | "cancelled"
    ) {
        return false;
    }
    if payment.expires_at <= now {
        return false;
    }
    compute_remaining_amount(&payment.expected_amount, &payment.received_amount) > 0
}

/// Builds the canonical EIP-681 ERC-20 transfer URI for the **remaining** amount due.
pub fn build_eip681_uri(payment: &PaymentRecord) -> Result<String, String> {
    let token = payment.token_address.trim();
    let dep = payment.deposit_address.trim();
    if token.is_empty() || dep.is_empty() || payment.chain_id <= 0 {
        return Err("payment missing token, deposit address, or chain id".to_string());
    }
    let remaining = compute_remaining_amount(&payment.expected_amount, &payment.received_amount);
    if remaining == 0 {
        return Err("payment has zero remaining balance".to_string());
    }
    Ok(format!(
        "ethereum:{token}@{}/transfer?address={dep}&uint256={remaining}",
        payment.chain_id
    ))
}

/// Renders an SVG QR code for a payable checkout invoice (default: EIP-681 Pay URI).
pub fn render_checkout_qr_svg(
    payment: &PaymentRecord,
    mode: QrMode,
    now: OffsetDateTime,
) -> Result<String, (QrRenderError, String)> {
    if !is_payment_payable(payment, now) {
        return Err((
            QrRenderError::NotPayable,
            "invoice is closed, expired, or already paid".to_string(),
        ));
    }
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
    let code =
        QrCode::with_error_correction_level(payload.as_bytes(), EcLevel::M).map_err(|e| {
            (
                QrRenderError::EncodeFailed,
                format!("QR encode failed: {e}"),
            )
        })?;
    let svg_doc = code
        .render::<svg::Color>()
        .min_dimensions(220, 220)
        .quiet_zone(true)
        .dark_color(svg::Color("#000000"))
        .light_color(svg::Color("#ffffff"))
        .build();
    Ok(svg_doc)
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

        // 6. Closed, expired, and overpaid invoices MUST refuse QR rendering.
        for status in ["complete", "confirmed", "swept", "expired", "cancelled"] {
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
    }
}
