//! SEPA native rail (feature `fiat`, off by default): EPC069-12
//! QR payloads, operator IBAN registration and camt statement
//! matching.
//!
//! Design source: `sweeproute-native-rails-20261229/REPORT.md`
//! section 2 and section 7(a). The money moves bank account to
//! bank account; this node never touches it. The QR payload is
//! data capture only (EPC069-12 v3.1): service tag `BCD`,
//! version `002`, character set `1` (UTF-8), `SCT`, optional BIC,
//! beneficiary name, IBAN, `EUR<amount>`, empty purpose, and one
//! remittance field — here always the ISO 11649 RF structured
//! creditor reference generated from the invoice id by the `sepa`
//! crate, never both structured and unstructured text.
//!
//! Confirmation honesty, stated exactly:
//! - The ONLY automatic confirmation on this rail is a bank
//!   statement entry whose structured RF reference AND amount
//!   both match an open invoice expectation. Its confirmation
//!   source is labelled, verbatim, `"bank statement match"`.
//! - Every other entry (unmatched, amount mismatch, debit,
//!   missing amount) goes to a review queue. Nothing else in
//!   this module confirms an invoice.
//! - Operator bank registration follows the same honest
//!   verification states as the UPI packet: a registration starts
//!   `unverified` and becomes `verified` only when the operator
//!   confirms the holder name matches the bank record. The node
//!   never verifies a bank account by itself.
//!
//! Fee reality, exposed verbatim by the operator API: there is
//! no scheme fee and no MDR on SEPA; any charge is the
//! operator's own bank account tariff, and nothing is deducted
//! in transit.
//!
//! Library use: IBAN validation, RF reference generation and
//! camt.052/camt.053 parsing are the `sepa` crate (0.12.0, MIT
//! OR Apache-2.0). QR rendering is the already-installed
//! `qrcode` crate. The EPC payload builder itself is spec-only
//! code, as the rails report found no Rust EPC library.

use qrcode::{render::svg, QrCode};

/// The exact confirmation-source label for a statement match.
/// API and UI surfaces must use this string verbatim.
pub const CONFIRMATION_SOURCE_BANK_STATEMENT_MATCH: &str = "bank statement match";

/// Fee reality for SEPA, as stated in the rails report. This is
/// the label the operator API exposes; do not shorten it into a
/// claim that SEPA is "free" without the bank-tariff clause.
pub const SEPA_FEE_REALITY: &str = "No scheme fee and no MDR: the EPC QR is data capture only and the transfer is a SEPA credit transfer between bank accounts. Any charge is the operator's own bank account tariff, not a percentage taken from the payment; nothing is deducted in transit.";

/// Which scope a native-rail account registration belongs to.
///
/// Native rails exist at BOTH scopes (Sohail, 2026-12-29):
/// the operator registers his own bank account, and each
/// merchant inside the operator can register his OWN rail
/// identity (his own IBAN here, his own EMVCo identifier in
/// `crate::emvco_rails`, a VPA on the UPI pattern). A merchant
/// rail invoice pays the merchant's own bank account directly;
/// the operator's account is not in that payment path. The
/// merchant id is the merchant's tenant id, taken from the
/// caller's session claims by the API layer — never from a
/// request body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RailAccountScope {
    /// The operator's own account.
    Operator,
    /// A merchant's own account, keyed by merchant (tenant) id.
    Merchant(String),
}

impl RailAccountScope {
    /// Stable wire name of the scope kind.
    #[must_use]
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Operator => "operator",
            Self::Merchant(_) => "merchant",
        }
    }

    /// The merchant id for a merchant-scope registration.
    #[must_use]
    pub fn merchant_id(&self) -> Option<&str> {
        match self {
            Self::Operator => None,
            Self::Merchant(id) => Some(id),
        }
    }
}

/// Honest verification state of an operator bank registration,
/// mirroring the UPI packet's states.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VerificationState {
    /// Registered by the operator; not yet confirmed against
    /// the bank record. This is the starting state, always.
    Unverified,
    /// The operator confirmed the holder name matches the name
    /// the bank holds. The node itself never sets this from a
    /// payload, a statement or a payer claim.
    Verified,
}

impl VerificationState {
    /// Stable wire name.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Unverified => "unverified",
            Self::Verified => "verified",
        }
    }
}

/// The operator-attestation transition every rail
/// registration shares. A registration starts
/// [`VerificationState::Unverified`], always; the operator
/// alone moves it to [`VerificationState::Verified`] after
/// confirming the holder name against the bank record, and
/// the node never sets it from a payload, a statement or a
/// payer claim. The transition lives here, once; each
/// registration type exposes only its stored state. (Before
/// the 2026-12-30 dedup pass, seven registration types each
/// carried a private copy of this body, and the pedantic
/// clippy set flagged the copies in the newer rails as dead
/// code.)
pub trait OperatorAttestation {
    /// Mutable access to the stored verification state.
    fn verification_mut(&mut self) -> &mut VerificationState;

    /// Record the operator's attestation for this
    /// registration.
    fn mark_verified_by_operator(&mut self) {
        *self.verification_mut() = VerificationState::Verified;
    }
}

/// Why a SEPA rail operation was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SepaError {
    /// IBAN failed the `sepa` crate's validation.
    InvalidIban(String),
    /// Holder name empty or longer than the EPC 70-char limit.
    InvalidHolderName,
    /// Amount was not a positive number of euro cents.
    InvalidAmount,
    /// The invoice id cannot form an RF reference.
    InvalidReference(String),
    /// The built payload exceeds the EPC 331-byte limit.
    PayloadTooLarge(usize),
    /// The statement XML did not parse.
    StatementParse(String),
    /// QR rendering failed.
    Qr(String),
}

impl std::fmt::Display for SepaError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidIban(why) => write!(f, "invalid IBAN: {why}"),
            Self::InvalidHolderName => write!(f, "holder name must be 1 to 70 characters"),
            Self::InvalidAmount => write!(f, "amount must be a positive number of euro cents"),
            Self::InvalidReference(why) => write!(f, "invalid invoice reference: {why}"),
            Self::PayloadTooLarge(n) => write!(f, "EPC payload is {n} bytes, over the 331 limit"),
            Self::StatementParse(why) => write!(f, "statement parse failed: {why}"),
            Self::Qr(why) => write!(f, "QR render failed: {why}"),
        }
    }
}

impl std::error::Error for SepaError {}

/// An operator's registered SEPA receiving account. Holds an
/// account identifier and the holder name exactly as the bank
/// holds it — never a bank password, PIN or token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OperatorBankAccount {
    iban: String,
    holder_name: String,
    bic: Option<String>,
    scope: RailAccountScope,
    verification: VerificationState,
}

impl OperatorAttestation for OperatorBankAccount {
    fn verification_mut(&mut self) -> &mut VerificationState {
        &mut self.verification
    }
}

impl OperatorBankAccount {
    /// Register an account. The IBAN is validated by the `sepa`
    /// crate and stored without spaces. The registration starts
    /// [`VerificationState::Unverified`] — always.
    ///
    /// # Errors
    /// Returns [`SepaError`] for an invalid IBAN or holder name.
    pub fn register(iban: &str, holder_name: &str, bic: Option<&str>) -> Result<Self, SepaError> {
        Self::register_scoped(iban, holder_name, bic, RailAccountScope::Operator)
    }

    /// Register an account at an explicit scope: the operator's
    /// own, or one merchant's own IBAN (merchant scope pays the
    /// merchant's bank account directly; the operator's account
    /// is not in that payment path). Starts `unverified` at
    /// both scopes.
    ///
    /// # Errors
    /// Returns [`SepaError`] for an invalid IBAN or holder name.
    pub fn register_scoped(
        iban: &str,
        holder_name: &str,
        bic: Option<&str>,
        scope: RailAccountScope,
    ) -> Result<Self, SepaError> {
        let parsed =
            sepa::validate_iban(iban).map_err(|e| SepaError::InvalidIban(e.to_string()))?;
        let name = holder_name.trim();
        if name.is_empty() || name.chars().count() > 70 {
            return Err(SepaError::InvalidHolderName);
        }
        Ok(Self {
            iban: parsed.as_str().replace(' ', ""),
            holder_name: name.to_string(),
            bic: bic.map(|b| b.trim().to_ascii_uppercase()),
            scope,
            verification: VerificationState::Unverified,
        })
    }

    /// The validated IBAN, without spaces.
    #[must_use]
    pub fn iban(&self) -> &str {
        &self.iban
    }

    /// The holder name as registered.
    #[must_use]
    pub fn holder_name(&self) -> &str {
        &self.holder_name
    }

    /// The optional BIC.
    #[must_use]
    pub fn bic(&self) -> Option<&str> {
        self.bic.as_deref()
    }

    /// The scope this registration belongs to.
    #[must_use]
    pub fn scope(&self) -> &RailAccountScope {
        &self.scope
    }

    /// The current honest verification state.
    #[must_use]
    pub fn verification(&self) -> VerificationState {
        self.verification
    }
}

/// Choose the SEPA account an invoice pays: the merchant's
/// own IBAN registration when he has one, otherwise the
/// operator's. The chosen account (and its scope) is what the
/// caller records on the invoice.
#[must_use]
pub fn select_sepa_account<'a>(
    accounts: &'a [OperatorBankAccount],
    merchant_id: Option<&str>,
) -> Option<&'a OperatorBankAccount> {
    if let Some(merchant_id) = merchant_id {
        let merchant_scope = RailAccountScope::Merchant(merchant_id.to_string());
        if let Some(found) = accounts.iter().find(|a| a.scope() == &merchant_scope) {
            return Some(found);
        }
    }
    accounts
        .iter()
        .find(|a| a.scope() == &RailAccountScope::Operator)
}

/// The structured RF creditor reference for an invoice id,
/// generated by the `sepa` crate (ISO 11649 check digits).
///
/// # Errors
/// Returns [`SepaError::InvalidReference`] when the id has no
/// usable alphanumeric core or is too long.
pub fn rf_reference_for_invoice(invoice_id: &str) -> Result<String, SepaError> {
    sepa::reference::RfReference::generate(invoice_id)
        .map(|r| r.as_str().to_string())
        .map_err(|e| SepaError::InvalidReference(e.to_string()))
}

/// Format euro cents as the EPC amount field body (`EUR12.34`).
fn eur_amount(amount_minor: i64) -> Result<String, SepaError> {
    if amount_minor <= 0 {
        return Err(SepaError::InvalidAmount);
    }
    Ok(format!(
        "EUR{}.{:02}",
        amount_minor / 100,
        amount_minor % 100
    ))
}

/// Build the EPC069-12 payload for one invoice: the account's
/// IBAN and holder name, the exact amount, and the invoice's
/// RF structured reference. At most 331 bytes by the standard.
///
/// # Errors
/// Returns [`SepaError`] for a bad amount, reference or an
/// over-long payload.
pub fn build_epc_payload(
    account: &OperatorBankAccount,
    amount_minor: i64,
    invoice_id: &str,
) -> Result<String, SepaError> {
    let reference = rf_reference_for_invoice(invoice_id)?;
    let lines = [
        "BCD",
        "002",
        "1",
        "SCT",
        account.bic().unwrap_or_default(),
        account.holder_name(),
        account.iban(),
        &eur_amount(amount_minor)?,
        "",
        &reference,
    ];
    let payload = lines.join("\n") + "\n";
    if payload.len() > 331 {
        return Err(SepaError::PayloadTooLarge(payload.len()));
    }
    Ok(payload)
}

/// Render any rail payload as an SVG QR code with the
/// already-installed `qrcode` crate.
///
/// # Errors
/// Returns [`SepaError::Qr`] when the payload cannot be encoded.
pub fn payload_qr_svg(payload: &str) -> Result<String, SepaError> {
    let code = QrCode::new(payload.as_bytes()).map_err(|e| SepaError::Qr(e.to_string()))?;
    Ok(code
        .render::<svg::Color<'_>>()
        .min_dimensions(200, 200)
        .dark_color(svg::Color("#000000"))
        .light_color(svg::Color("#ffffff"))
        .build())
}

/// Which camt statement format an import carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatementKind {
    /// camt.053 end-of-day statement.
    Camt053,
    /// camt.052 intraday report.
    Camt052,
}

/// One statement entry, normalised across camt.052 and
/// camt.053. Amounts are signed cents from the bank's own
/// booking (credit positive); `None` means the statement did
/// not determine the figure, never a guessed zero.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatementEntry {
    /// The account IBAN the statement covers, when reported.
    pub account_iban: Option<String>,
    /// Signed amount in cents; credit is positive.
    pub signed_amount_minor: Option<i64>,
    /// ISO currency of the entry amount, when reported.
    pub currency: Option<String>,
    /// The structured RF creditor reference, when present.
    pub structured_reference: Option<String>,
    /// The unstructured remittance text, when present.
    pub remittance_text: Option<String>,
}

fn normalise_entry(account_iban: Option<String>, entry: &sepa::CashEntry) -> StatementEntry {
    let structured_reference = entry
        .remittance()
        .and_then(|r| r.creditor_reference())
        .map(|c| c.reference.replace(' ', "").to_ascii_uppercase());
    StatementEntry {
        account_iban,
        signed_amount_minor: entry.signed_ct(),
        currency: entry.amount.currency.clone(),
        structured_reference,
        remittance_text: entry.remittance_text().map(|t| t.into_owned()),
    }
}

/// Import a camt.053 or camt.052 statement into normalised
/// entries.
///
/// The camt.052 quirk from the library report is handled here:
/// camt.052's account IBAN is an `Option<AccountId>` whose
/// `Debug` output is masked, while camt.053's reads string-like
/// through `Deref`. Both are therefore read through `Display`
/// (`to_string`), never `Debug`, so no masked value can leak
/// into matching or logs.
///
/// # Errors
/// Returns [`SepaError::StatementParse`] for malformed XML.
pub fn import_statement(xml: &str, kind: StatementKind) -> Result<Vec<StatementEntry>, SepaError> {
    let mut entries = Vec::new();
    match kind {
        StatementKind::Camt053 => {
            let doc = sepa::camt053::parse_camt053(xml)
                .map_err(|e| SepaError::StatementParse(e.to_string()))?;
            for statement in &doc.statements {
                let iban = statement.account.iban.as_ref().map(ToString::to_string);
                entries.extend(
                    statement
                        .entries
                        .iter()
                        .map(|e| normalise_entry(iban.clone(), e)),
                );
            }
        }
        StatementKind::Camt052 => {
            let doc = sepa::camt052::parse_camt052(xml)
                .map_err(|e| SepaError::StatementParse(e.to_string()))?;
            for report in &doc.reports {
                // Option<AccountId>: Display gives the real IBAN;
                // Debug would give the masked form.
                let iban = report.account.iban.as_ref().map(ToString::to_string);
                entries.extend(
                    report
                        .entries
                        .iter()
                        .map(|e| normalise_entry(iban.clone(), e)),
                );
            }
        }
    }
    Ok(entries)
}

/// An open invoice the matcher may confirm: its RF reference
/// and its exact amount in euro cents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SepaInvoiceExpectation {
    /// Invoice identifier the expectation belongs to.
    pub invoice_id: String,
    /// The RF reference generated for this invoice.
    pub rf_reference: String,
    /// Exact expected amount in euro cents.
    pub amount_minor: i64,
    /// The merchant the invoice belongs to, when it is a
    /// merchant-scope invoice. Carried into the confirmation
    /// record so the operator fee pull can name merchant +
    /// invoice exactly.
    pub merchant_id: Option<String>,
    /// Reference to the stored FX rate used for this invoice
    /// (provider + rate date + pair, as recorded by the FX
    /// quotes packet), when one was stored. The fiat fee is
    /// pulled from the operator's main stablecoin wallet via
    /// its capped allowance at this stored rate — never at a
    /// fetch-time or live rate.
    pub fx_rate_ref: Option<String>,
}

/// The outcome of matching one statement entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MatchOutcome {
    /// The entry's structured reference and amount both match
    /// an expectation. This is the only automatic confirmation
    /// on this rail; `confirmation_source` is always exactly
    /// `"bank statement match"`.
    Confirmed {
        /// The confirmed invoice.
        invoice_id: String,
        /// The merchant the invoice belongs to, when any.
        merchant_id: Option<String>,
        /// Confirmed fiat amount in minor units, from the
        /// statement entry itself.
        amount_minor: i64,
        /// Confirmed fiat currency (always `EUR` on this rail).
        currency: &'static str,
        /// The stored FX rate reference carried from the
        /// invoice expectation, when one was stored.
        fx_rate_ref: Option<String>,
        /// Always [`CONFIRMATION_SOURCE_BANK_STATEMENT_MATCH`].
        confirmation_source: &'static str,
    },
    /// The entry did not fully match. It confirms nothing and
    /// waits for an operator to review it.
    Review {
        /// Why the entry is in the review queue.
        reason: String,
    },
}

/// Match statement entries against open invoice expectations.
///
/// A confirmation requires all of: a credit entry, a
/// structured RF reference equal to an expectation's reference,
/// and an amount exactly equal to that expectation's amount.
/// A reference match with a different amount is a partial
/// payment and goes to review — it never confirms.
#[must_use]
pub fn match_entries(
    entries: &[StatementEntry],
    expectations: &[SepaInvoiceExpectation],
) -> Vec<MatchOutcome> {
    entries
        .iter()
        .map(|entry| {
            let Some(reference) = &entry.structured_reference else {
                return MatchOutcome::Review {
                    reason: "no structured reference on entry".to_string(),
                };
            };
            let Some(expected) = expectations
                .iter()
                .find(|e| e.rf_reference.eq_ignore_ascii_case(reference))
            else {
                return MatchOutcome::Review {
                    reason: format!("unmatched reference {reference}"),
                };
            };
            match entry.signed_amount_minor {
                Some(amount) if amount == expected.amount_minor => MatchOutcome::Confirmed {
                    invoice_id: expected.invoice_id.clone(),
                    merchant_id: expected.merchant_id.clone(),
                    amount_minor: amount,
                    currency: "EUR",
                    fx_rate_ref: expected.fx_rate_ref.clone(),
                    confirmation_source: CONFIRMATION_SOURCE_BANK_STATEMENT_MATCH,
                },
                Some(amount) if amount > 0 => MatchOutcome::Review {
                    reason: format!(
                        "amount mismatch for invoice {}: expected {} cents, statement shows {amount} cents (partial or wrong amount)",
                        expected.invoice_id, expected.amount_minor
                    ),
                },
                Some(_) => MatchOutcome::Review {
                    reason: format!(
                        "entry for invoice {} is not a credit",
                        expected.invoice_id
                    ),
                },
                None => MatchOutcome::Review {
                    reason: format!(
                        "statement did not determine an amount for invoice {}",
                        expected.invoice_id
                    ),
                },
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const IBAN: &str = "DE89370400440532013000";

    fn account() -> OperatorBankAccount {
        OperatorBankAccount::register(IBAN, "SweepRoute Operator", Some("COBADEHDXXX"))
            .expect("valid registration")
    }

    #[test]
    fn registration_starts_unverified_and_validates_iban() {
        let account = account();
        assert_eq!(account.verification(), VerificationState::Unverified);
        assert_eq!(account.verification().as_str(), "unverified");
        assert!(OperatorBankAccount::register("DE89370400440532013001", "Name", None).is_err());
        assert!(OperatorBankAccount::register(IBAN, "", None).is_err());
        let mut account = account;
        account.mark_verified_by_operator();
        assert_eq!(account.verification().as_str(), "verified");
    }

    #[test]
    fn merchant_sepa_account_wins_over_operator_for_an_invoice() {
        let operator = account();
        let merchant = OperatorBankAccount::register_scoped(
            "NL91ABNA0417164300",
            "Merchant Holder",
            None,
            RailAccountScope::Merchant("tenant-7".to_string()),
        )
        .expect("merchant registration");
        assert_eq!(merchant.verification().as_str(), "unverified");
        let all = [operator, merchant];
        let chosen = select_sepa_account(&all, Some("tenant-7")).expect("chosen");
        assert_eq!(chosen.iban(), "NL91ABNA0417164300");
        let fallback = select_sepa_account(&all, Some("tenant-9")).expect("fallback");
        assert_eq!(fallback.iban(), IBAN);
        assert_eq!(fallback.scope().as_str(), "operator");
    }

    #[test]
    fn epc_payload_exact_shape_and_reference() {
        let payload = build_epc_payload(&account(), 15_542, "INV20260042").expect("payload");
        let reference = rf_reference_for_invoice("INV20260042").expect("rf");
        assert!(reference.starts_with("RF"));
        let expected = format!(
            "BCD\n002\n1\nSCT\nCOBADEHDXXX\nSweepRoute Operator\n{IBAN}\nEUR155.42\n\n{reference}\n"
        );
        assert_eq!(payload, expected);
        assert!(payload.len() <= 331);
        assert!(build_epc_payload(&account(), 0, "INV1").is_err());
    }

    #[test]
    fn epc_payload_renders_as_qr_svg() {
        let payload = build_epc_payload(&account(), 100, "INV1").expect("payload");
        let svg = payload_qr_svg(&payload).expect("svg");
        assert!(svg.contains("<svg"));
    }

    const CAMT053_MATCH: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<Document xmlns="urn:iso:std:iso:20022:tech:xsd:camt.053.001.08">
  <BkToCstmrStmt>
    <GrpHdr><MsgId>STMT-1</MsgId><CreDtTm>2026-07-14T23:59:00</CreDtTm></GrpHdr>
    <Stmt>
      <Id>S1</Id>
      <Acct><Id><IBAN>DE89370400440532013000</IBAN></Id></Acct>
      <Bal><Tp><CdOrPrtry><Cd>CLBD</Cd></CdOrPrtry></Tp><Amt Ccy="EUR">155.42</Amt><CdtDbtInd>CRDT</CdtDbtInd><Dt><Dt>2026-07-14</Dt></Dt></Bal>
      <Ntry>
        <Amt Ccy="EUR">155.42</Amt><CdtDbtInd>CRDT</CdtDbtInd><Sts>BOOK</Sts>
        <BookgDt><Dt>2026-07-14</Dt></BookgDt>
        <NtryDtls><TxDtls>
          <Amt Ccy="EUR">155.42</Amt><CdtDbtInd>CRDT</CdtDbtInd>
          <RmtInf><Strd><CdtrRefInf><Ref>RFREF</Ref><Tp><CdOrPrtry><Cd>SCOR</Cd></CdOrPrtry><Issr>ISO</Issr></Tp></CdtrRefInf></Strd></RmtInf>
        </TxDtls></NtryDtls>
      </Ntry>
    </Stmt>
  </BkToCstmrStmt>
</Document>"#;

    fn camt053_with(reference: &str, amount: &str, direction: &str) -> String {
        CAMT053_MATCH
            .replace("RFREF", reference)
            .replace("155.42", amount)
            .replace("CRDT", direction)
    }

    #[test]
    fn statement_match_confirms_with_exact_source_label() {
        let reference = rf_reference_for_invoice("INV20260042").expect("rf");
        let xml = camt053_with(&reference, "155.42", "CRDT");
        let entries = import_statement(&xml, StatementKind::Camt053).expect("import");
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].account_iban.as_deref(), Some(IBAN));
        assert_eq!(
            entries[0].structured_reference.as_deref(),
            Some(reference.as_str())
        );
        let outcomes = match_entries(
            &entries,
            &[SepaInvoiceExpectation {
                invoice_id: "INV20260042".to_string(),
                rf_reference: reference,
                amount_minor: 15_542,
                merchant_id: Some("tenant-7".to_string()),
                fx_rate_ref: Some("ecb:2026-07-14:EUR/USD".to_string()),
            }],
        );
        assert_eq!(
            outcomes,
            vec![MatchOutcome::Confirmed {
                invoice_id: "INV20260042".to_string(),
                merchant_id: Some("tenant-7".to_string()),
                amount_minor: 15_542,
                currency: "EUR",
                fx_rate_ref: Some("ecb:2026-07-14:EUR/USD".to_string()),
                confirmation_source: "bank statement match",
            }]
        );
    }

    #[test]
    fn partial_unmatched_and_debit_entries_go_to_review() {
        let reference = rf_reference_for_invoice("INV20260042").expect("rf");
        let expectation = [SepaInvoiceExpectation {
            invoice_id: "INV20260042".to_string(),
            rf_reference: reference.clone(),
            amount_minor: 15_542,
            merchant_id: None,
            fx_rate_ref: None,
        }];
        // Partial amount: review, never confirmed.
        let xml = camt053_with(&reference, "100.00", "CRDT");
        let entries = import_statement(&xml, StatementKind::Camt053).expect("import");
        assert!(matches!(
            match_entries(&entries, &expectation)[0],
            MatchOutcome::Review { .. }
        ));
        // Unknown reference: review.
        let other = rf_reference_for_invoice("OTHER9").expect("rf");
        let xml = camt053_with(&other, "155.42", "CRDT");
        let entries = import_statement(&xml, StatementKind::Camt053).expect("import");
        assert!(matches!(
            match_entries(&entries, &expectation)[0],
            MatchOutcome::Review { .. }
        ));
        // Debit with the right reference: review, never confirmed.
        let xml = camt053_with(&reference, "155.42", "DBIT");
        let entries = import_statement(&xml, StatementKind::Camt053).expect("import");
        assert!(matches!(
            match_entries(&entries, &expectation)[0],
            MatchOutcome::Review { .. }
        ));
    }

    #[test]
    fn camt052_import_handles_option_account_id() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<Document xmlns="urn:iso:std:iso:20022:tech:xsd:camt.052.001.08">
  <BkToCstmrAcctRpt>
    <GrpHdr><MsgId>RPT-1</MsgId><CreDtTm>2026-07-14T11:00:00</CreDtTm></GrpHdr>
    <Rpt>
      <Id>INTRADAY-1</Id>
      <Acct><Id><IBAN>DE89370400440532013000</IBAN></Id></Acct>
    </Rpt>
  </BkToCstmrAcctRpt>
</Document>"#;
        let entries = import_statement(xml, StatementKind::Camt052).expect("import");
        assert!(entries.is_empty());
        assert!(import_statement("<broken", StatementKind::Camt052).is_err());
    }
}
