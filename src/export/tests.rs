//! Tests for the invoice export boundary.

use super::{invoice_to_pdf, invoices_to_csv, ExportError, InvoiceExportRow};

fn row() -> InvoiceExportRow {
    InvoiceExportRow {
        invoice_id: "inv-1001".to_string(),
        status: "paid".to_string(),
        currency: "USD".to_string(),
        amount_minor: 12_500,
        recipient: "0x209693Bc6afc0C5328bA36FaF03C514EF312287C".to_string(),
    }
}

#[test]
fn csv_has_a_header_and_one_line_per_row() {
    let bytes = invoices_to_csv(&[row(), row()]).expect("csv must render");
    let text = String::from_utf8(bytes).expect("csv is utf-8");
    let mut lines = text.lines();
    assert_eq!(
        lines.next(),
        Some("invoice_id,status,currency,amount_minor,recipient")
    );
    assert_eq!(
        lines.next(),
        Some("inv-1001,paid,USD,12500,0x209693Bc6afc0C5328bA36FaF03C514EF312287C")
    );
    assert_eq!(lines.count(), 1);
}

#[test]
fn csv_escapes_fields_with_commas_and_quotes() {
    let mut tricky = row();
    tricky.status = "paid, in \"full\"".to_string();
    let bytes = invoices_to_csv(&[tricky]).expect("csv must render");
    let text = String::from_utf8(bytes).expect("csv is utf-8");
    assert!(
        text.contains("\"paid, in \"\"full\"\"\""),
        "csv library must quote and double inner quotes: {text}"
    );
}

#[test]
fn csv_refuses_an_empty_row_set() {
    assert_eq!(invoices_to_csv(&[]), Err(ExportError::NoRows));
}

#[test]
fn pdf_starts_with_the_pdf_magic_and_is_not_empty() {
    let bytes = invoice_to_pdf(&row()).expect("pdf must render");
    assert!(bytes.len() > 200, "pdf too small: {}", bytes.len());
    assert_eq!(&bytes[..5], b"%PDF-");
}

#[test]
fn csv_neutralises_formula_trigger_characters() {
    for trigger in ['=', '+', '-', '@', '\t', '\r'] {
        let mut evil = row();
        evil.status = format!("{trigger}2+2");
        evil.recipient = format!("{trigger}cmd");
        let bytes = invoices_to_csv(&[evil]).expect("csv must render");
        let text = String::from_utf8(bytes).expect("csv is utf-8");
        let line = text.lines().nth(1).expect("one data line");
        assert!(
            line.contains(&format!("'{trigger}")),
            "trigger {trigger:?} must be quote-prefixed: {line}"
        );
        assert!(
            !line.contains(&format!(",{trigger}")),
            "no raw trigger cell may remain: {line}"
        );
    }
}

#[test]
fn csv_leaves_amounts_and_plain_text_unchanged() {
    let mut neg = row();
    neg.amount_minor = -500;
    let bytes = invoices_to_csv(&[neg]).expect("csv must render");
    let text = String::from_utf8(bytes).expect("csv is utf-8");
    assert!(text.contains(",-500,"), "integer amount untouched: {text}");
    assert!(
        text.contains("inv-1001,paid,USD"),
        "plain cells untouched: {text}"
    );
}
