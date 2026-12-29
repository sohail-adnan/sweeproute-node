//! Invoice export boundary (feature `export`, off by default:
//! no PDF or CSV code, no `printpdf` or `csv` dependency and no
//! behaviour change in a default or minimal build).
//!
//! Scope of this packet is the export boundary only: turn invoice
//! rows a caller already loaded into CSV bytes, or one invoice
//! into a one-page PDF, both in memory. There is no route, no
//! file write and no download handling here; serving the bytes
//! is a separate packet. Amounts pass through as the integer
//! minor units the caller stored — no fee, split or currency
//! maths happens here (that stays in `sweeproute-core`).
//!
//! Libraries: `printpdf =0.14.0` (MIT AND BSD-3-Clause) builds
//! the PDF from library ops with its builtin Helvetica font and
//! renders to bytes; `csv =1.4.0` (MIT OR Unlicense) writes rows
//! through its serde serialiser, so quoting and escaping are the
//! library's, never hand-rolled. This module is mapping glue
//! only: row shape, page layout positions, error mapping.
//!
//! Fail-closed contract: an empty CSV row set is refused (an
//! export with no rows is a caller bug, not a header-only file),
//! and any library error becomes [`ExportError`] with no partial
//! bytes returned.

use std::fmt;

use printpdf::{
    BuiltinFont, Mm, Op, PdfDocument, PdfFontHandle, PdfPage, PdfSaveOptions, Pt, TextItem,
};
use serde::Serialize;

/// One invoice row as exported. Field order is the CSV column
/// order and the PDF line order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct InvoiceExportRow {
    /// Invoice identifier.
    pub invoice_id: String,
    /// Invoice status text, as stored by the caller.
    pub status: String,
    /// Three-letter currency code, as stored by the caller.
    pub currency: String,
    /// Amount in the currency's minor units, passed through as-is.
    pub amount_minor: i64,
    /// Recipient address text, as stored by the caller.
    pub recipient: String,
}

/// Render invoice rows as CSV bytes: one header row plus one row
/// per invoice, escaped by the `csv` library.
pub fn invoices_to_csv(rows: &[InvoiceExportRow]) -> Result<Vec<u8>, ExportError> {
    if rows.is_empty() {
        return Err(ExportError::NoRows);
    }
    let mut writer = csv::Writer::from_writer(Vec::new());
    for row in rows {
        writer
            .serialize(neutralised_row(row))
            .map_err(|err| ExportError::Csv(err.to_string()))?;
    }
    writer
        .into_inner()
        .map_err(|err| ExportError::Csv(err.to_string()))
}

/// Render one invoice as a one-page A4 PDF: a title line plus the
/// row's fields, set in the library's builtin Helvetica.
pub fn invoice_to_pdf(row: &InvoiceExportRow) -> Result<Vec<u8>, ExportError> {
    let lines = [
        format!("Invoice {}", row.invoice_id),
        format!("Status: {}", row.status),
        format!("Amount (minor units): {}", row.amount_minor),
        format!("Currency: {}", row.currency),
        format!("Recipient: {}", row.recipient),
    ];
    let mut ops = vec![
        Op::StartTextSection,
        Op::SetTextCursor {
            pos: printpdf::Point::new(Mm(20.0), Mm(277.0)),
        },
        Op::SetFont {
            font: PdfFontHandle::Builtin(BuiltinFont::Helvetica),
            size: Pt(12.0),
        },
        Op::SetLineHeight { lh: Pt(16.0) },
    ];
    for (index, line) in lines.iter().enumerate() {
        if index > 0 {
            ops.push(Op::AddLineBreak);
        }
        ops.push(Op::ShowText {
            items: vec![TextItem::Text(line.clone())],
        });
    }
    ops.push(Op::EndTextSection);

    let page = PdfPage::new(Mm(210.0), Mm(297.0), ops);
    let mut doc = PdfDocument::new("SweepRoute invoice");
    let bytes = doc
        .with_pages(vec![page])
        .save(&PdfSaveOptions::default(), &mut Vec::new());
    if bytes.is_empty() {
        return Err(ExportError::PdfEmpty);
    }
    Ok(bytes)
}

/// Spreadsheet formula-injection guard: a text cell whose first
/// character is one of `=`, `+`, `-`, `@`, tab or carriage return
/// is prefixed with a single quote, so spreadsheet applications
/// show the literal text instead of evaluating it as a formula.
/// `amount_minor` is an integer and is never touched.
fn neutralise_cell(value: &str) -> String {
    match value.chars().next() {
        Some('=' | '+' | '-' | '@' | '\t' | '\r') => format!("'{value}"),
        _ => value.to_string(),
    }
}

fn neutralised_row(row: &InvoiceExportRow) -> InvoiceExportRow {
    InvoiceExportRow {
        invoice_id: neutralise_cell(&row.invoice_id),
        status: neutralise_cell(&row.status),
        currency: neutralise_cell(&row.currency),
        amount_minor: row.amount_minor,
        recipient: neutralise_cell(&row.recipient),
    }
}

/// Why an export could not be produced. Every variant is a
/// refusal: no partial bytes are returned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExportError {
    /// The CSV export was given no rows at all.
    NoRows,
    /// The `csv` library refused a row or the final flush.
    Csv(String),
    /// The `printpdf` library produced no bytes.
    PdfEmpty,
}

impl fmt::Display for ExportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoRows => f.write_str("invoice export needs at least one row"),
            Self::Csv(err) => write!(f, "csv export failed: {err}"),
            Self::PdfEmpty => f.write_str("pdf export produced no bytes"),
        }
    }
}

impl std::error::Error for ExportError {}

#[cfg(test)]
mod tests;
