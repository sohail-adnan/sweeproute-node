//! The Gmail trust gate (pure): one raw message plus the
//! connection's sender allowlist in, one judged alert out.
//!
//! The gate is the design's authentication rule, exactly:
//! - The sender (the message's `From` mailbox) must be on the
//!   merchant's allowlist. Any other sender is rejected; the
//!   poller's list query already restricts fetching to
//!   allowlisted senders, so this is the second wall, not the
//!   only one.
//! - The `Authentication-Results` field written by Gmail
//!   itself (authserv-id `mx.google.com`, read with the
//!   `email-headers` library, which believes only the topmost
//!   field from a trusted authserv-id — a forged field the
//!   sender added below it is never the one read) must show
//!   SPF pass AND a DKIM pass whose signing domain is the
//!   allowlist entry's bank domain. Anything missing, failed
//!   or misaligned is rejected with the reason recorded.
//! - Fail closed: an unparseable message confirms nothing.
//!
//! Nothing here does I/O. The judged body text is returned
//! for extraction and then dropped by the caller; it is
//! never stored.

use email_headers::{AuthResult, AuthenticationResults, Limits, Trusted};
use mail_parser::MessageParser;

/// Gmail's own authserv-id: the only Authentication-Results
/// writer this channel believes.
const GMAIL_AUTHSERV_ID: &str = "mx.google.com";

/// One allowlist pair from the connection row: the bank's
/// alert sender address and the domain its DKIM signature
/// must carry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AllowlistEntry {
    pub sender: String,
    pub dkim_domain: String,
}

/// Read the allowlist pairs out of the stored JSON value.
/// Malformed entries are dropped, never guessed at.
#[must_use]
pub fn parse_allowlist(value: &serde_json::Value) -> Vec<AllowlistEntry> {
    let Some(entries) = value.as_array() else {
        return Vec::new();
    };
    entries
        .iter()
        .filter_map(|entry| {
            let sender = entry.get("sender")?.as_str()?.trim().to_lowercase();
            let dkim_domain = entry.get("dkimDomain")?.as_str()?.trim().to_lowercase();
            if sender.contains('@') && dkim_domain.contains('.') {
                Some(AllowlistEntry {
                    sender,
                    dkim_domain,
                })
            } else {
                None
            }
        })
        .collect()
}

/// Whether a judged message passed the trust gate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Verified,
    Rejected,
}

impl Verdict {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Verified => "verified",
            Self::Rejected => "rejected",
        }
    }
}

/// The outcome of judging one message. The authentication
/// facts are recorded on the alert row either way; the body
/// text is carried only for a verified message, for the
/// caller's extraction step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JudgedAlert {
    pub sender: String,
    pub dkim_domain: Option<String>,
    pub spf_result: Option<String>,
    pub dkim_result: Option<String>,
    pub verdict: Verdict,
    pub reject_reason: Option<&'static str>,
    pub body_text: Option<String>,
}

fn rejected(
    sender: String,
    reason: &'static str,
    spf_result: Option<String>,
    dkim_result: Option<String>,
    dkim_domain: Option<String>,
) -> JudgedAlert {
    JudgedAlert {
        sender,
        dkim_domain,
        spf_result,
        dkim_result,
        verdict: Verdict::Rejected,
        reject_reason: Some(reason),
        body_text: None,
    }
}

/// Judge one raw message against the allowlist.
#[must_use]
pub fn judge(raw: &[u8], allowlist: &[AllowlistEntry]) -> JudgedAlert {
    let Some(message) = MessageParser::new().parse(raw) else {
        return rejected(String::new(), "unparseable_message", None, None, None);
    };
    let sender = message
        .from()
        .and_then(|list| list.first())
        .and_then(|mailbox| mailbox.address().map(str::to_lowercase))
        .unwrap_or_default();
    if sender.is_empty() {
        return rejected(sender, "missing_sender", None, None, None);
    }
    let trusted = Trusted::exact_authserv_ids([GMAIL_AUTHSERV_ID]);
    let results =
        AuthenticationResults::from_headers(message.headers(), &trusted, &Limits::default());
    let spf_result = results
        .as_ref()
        .and_then(|r| r.spf.as_ref().map(|info| info.result.to_string()));
    let dkim_result = results
        .as_ref()
        .and_then(|r| r.dkim.as_ref().map(|info| info.result.to_string()));
    let first_dkim_domain = results
        .as_ref()
        .and_then(|r| r.dkim_results.first().and_then(|info| info.domain.clone()));
    let Some(entry) = allowlist.iter().find(|entry| entry.sender == sender) else {
        return rejected(
            sender,
            "sender_not_allowlisted",
            spf_result,
            dkim_result,
            first_dkim_domain,
        );
    };
    let Some(results) = results else {
        return rejected(
            sender,
            "auth_results_missing",
            spf_result,
            dkim_result,
            first_dkim_domain,
        );
    };
    let spf_pass = results
        .spf
        .as_ref()
        .is_some_and(|info| info.result == AuthResult::Pass);
    if !spf_pass {
        return rejected(
            sender,
            "spf_not_pass",
            spf_result,
            dkim_result,
            first_dkim_domain,
        );
    }
    if results.dkim_results.is_empty() {
        return rejected(sender, "dkim_missing", spf_result, dkim_result, None);
    }
    let aligned = results.dkim_results.iter().find(|info| {
        info.result == AuthResult::Pass
            && info
                .domain
                .as_deref()
                .is_some_and(|domain| domain.eq_ignore_ascii_case(&entry.dkim_domain))
    });
    let Some(aligned) = aligned else {
        let any_pass = results
            .dkim_results
            .iter()
            .any(|info| info.result == AuthResult::Pass);
        return rejected(
            sender,
            if any_pass {
                "dkim_domain_misaligned"
            } else {
                "dkim_not_pass"
            },
            spf_result,
            dkim_result,
            first_dkim_domain,
        );
    };
    let body_text = message
        .body_text(0)
        .map(|text| text.into_owned())
        .or_else(|| {
            message
                .body_html(0)
                .and_then(|html| html2text::from_read(html.as_bytes(), 100).ok())
        });
    JudgedAlert {
        sender,
        dkim_domain: aligned.domain.clone(),
        spf_result,
        dkim_result,
        verdict: Verdict::Verified,
        reject_reason: None,
        body_text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn allowlist() -> Vec<AllowlistEntry> {
        vec![AllowlistEntry {
            sender: "alerts@hdfcbank.com".to_string(),
            dkim_domain: "hdfcbank.com".to_string(),
        }]
    }

    fn message(auth_results: &str, from: &str) -> Vec<u8> {
        format!(
            "Authentication-Results: {auth_results}\r\n\
             From: {from}\r\n\
             Subject: Payment received\r\n\
             Content-Type: text/plain; charset=utf-8\r\n\r\n\
             You received INR 1,000.00 from TEST PAYER. UTR: HDFC123456789012\r\n"
        )
        .into_bytes()
    }

    #[test]
    fn verified_when_spf_and_aligned_dkim_pass() {
        let raw = message(
            "mx.google.com; spf=pass smtp.mailfrom=hdfcbank.com; \
             dkim=pass header.d=hdfcbank.com",
            "HDFC Bank <alerts@hdfcbank.com>",
        );
        let judged = judge(&raw, &allowlist());
        assert_eq!(judged.verdict, Verdict::Verified);
        assert_eq!(judged.dkim_domain.as_deref(), Some("hdfcbank.com"));
        assert!(judged.body_text.is_some());
    }

    #[test]
    fn spf_fail_is_rejected() {
        let raw = message(
            "mx.google.com; spf=fail smtp.mailfrom=hdfcbank.com; \
             dkim=pass header.d=hdfcbank.com",
            "alerts@hdfcbank.com",
        );
        let judged = judge(&raw, &allowlist());
        assert_eq!(judged.verdict, Verdict::Rejected);
        assert_eq!(judged.reject_reason, Some("spf_not_pass"));
    }

    #[test]
    fn dkim_domain_misaligned_is_rejected() {
        let raw = message(
            "mx.google.com; spf=pass smtp.mailfrom=hdfcbank.com; \
             dkim=pass header.d=evil.example",
            "alerts@hdfcbank.com",
        );
        let judged = judge(&raw, &allowlist());
        assert_eq!(judged.verdict, Verdict::Rejected);
        assert_eq!(judged.reject_reason, Some("dkim_domain_misaligned"));
    }

    #[test]
    fn non_allowlisted_sender_is_rejected() {
        let raw = message(
            "mx.google.com; spf=pass smtp.mailfrom=other.com; \
             dkim=pass header.d=other.com",
            "alerts@other.com",
        );
        let judged = judge(&raw, &allowlist());
        assert_eq!(judged.verdict, Verdict::Rejected);
        assert_eq!(judged.reject_reason, Some("sender_not_allowlisted"));
    }

    #[test]
    fn forged_lower_auth_results_field_is_not_believed() {
        // The genuine Gmail field (topmost) says fail; the
        // sender-added field below it claims pass. Only the
        // trusted topmost field may be read.
        let raw = format!(
            "Authentication-Results: mx.google.com; spf=fail smtp.mailfrom=hdfcbank.com; \
             dkim=fail header.d=hdfcbank.com\r\n\
             Authentication-Results: mx.google.com; spf=pass smtp.mailfrom=hdfcbank.com; \
             dkim=pass header.d=hdfcbank.com\r\n\
             From: alerts@hdfcbank.com\r\n\r\nbody\r\n"
        )
        .into_bytes();
        let judged = judge(&raw, &allowlist());
        assert_eq!(judged.verdict, Verdict::Rejected);
        assert_eq!(judged.reject_reason, Some("spf_not_pass"));
    }

    #[test]
    fn missing_auth_results_is_rejected() {
        let raw = b"From: alerts@hdfcbank.com\r\n\r\nbody\r\n".to_vec();
        let judged = judge(&raw, &allowlist());
        assert_eq!(judged.verdict, Verdict::Rejected);
        assert_eq!(judged.reject_reason, Some("auth_results_missing"));
    }

    #[test]
    fn allowlist_parsing_drops_malformed_entries() {
        let value = serde_json::json!([
            {"sender": "Alerts@HDFCBank.com", "dkimDomain": "HDFCBank.com"},
            {"sender": "not-an-address", "dkimDomain": "x.com"},
            {"sender": "a@b.com"},
            "junk"
        ]);
        let parsed = parse_allowlist(&value);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].sender, "alerts@hdfcbank.com");
        assert_eq!(parsed[0].dkim_domain, "hdfcbank.com");
    }
}
