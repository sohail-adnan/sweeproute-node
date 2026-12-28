//! Checkout popup/embed snippet builder (feature `checkout-popup`,
//! off by default: no embed builder, no `url` dependency from this
//! feature and no behaviour change in a default or minimal build).
//!
//! Scope of this packet is the embed snippet only: given a public
//! origin and an invoice id, build the one canonical iframe snippet
//! a merchant page pastes in to open the hosted checkout as a
//! popup/embed. There is no route, no page rendering (that is the
//! `checkout-hosted` packet) and no JavaScript of our own — the
//! snippet is a single plain `iframe` element.
//!
//! Library: `url =2.5.9` (MIT OR Apache-2.0), already in the tree as
//! the `checkout` / `chains-alloy` dependency. Parsing, origin
//! handling and percent-encoding of the invoice id path segment are
//! entirely the library's; this module is thin glue only — the
//! fail-closed allowlist and shape rules around the library calls.
//!
//! Fail-closed contract: the origin must be a plain `https` origin
//! (no credentials, no path beyond `/`, no query or fragment) and
//! must match an entry of the caller's allowlist exactly, after both
//! sides are parsed and normalised by `url`. An empty allowlist
//! refuses everything. The invoice id must be non-empty text with no
//! control characters; it is placed in the URL as one path segment,
//! so characters such as space, `/`, `?` and `#` are percent-encoded
//! by the library and can never change the URL's shape.

use std::fmt;

use url::Url;

/// Build the embed iframe URL for `invoice_id` under `origin`.
///
/// The URL is `origin` plus the two path segments `pay` and the
/// invoice id, for example
/// `https://pay.example.com/pay/inv-001`. `origin` must pass the
/// allowlist and shape rules described in the module docs.
pub fn build_embed_url(
    allowed_origins: &[&str],
    origin: &str,
    invoice_id: &str,
) -> Result<Url, CheckoutPopupError> {
    if invoice_id.trim().is_empty() {
        return Err(CheckoutPopupError::EmptyInvoiceId);
    }
    if invoice_id.chars().any(char::is_control) {
        return Err(CheckoutPopupError::ControlCharacters);
    }
    let mut url = parse_allowed_origin(allowed_origins, origin)?;
    {
        let mut segments = url
            .path_segments_mut()
            .map_err(|()| CheckoutPopupError::OriginNotJoinable)?;
        segments.pop_if_empty().push("pay").push(invoice_id);
    }
    Ok(url)
}

/// Build the complete embed snippet: one `iframe` element whose
/// `src` is [`build_embed_url`], attribute-escaped. The snippet
/// carries no script and no external asset beyond the checkout URL
/// itself.
pub fn render_embed_snippet(
    allowed_origins: &[&str],
    origin: &str,
    invoice_id: &str,
) -> Result<String, CheckoutPopupError> {
    let url = build_embed_url(allowed_origins, origin, invoice_id)?;
    let src = escape_attribute(url.as_str());
    Ok(format!(
        "<iframe src=\"{src}\" title=\"SweepRoute checkout\" \
         width=\"420\" height=\"640\" loading=\"lazy\" \
         sandbox=\"allow-forms allow-scripts allow-same-origin\"></iframe>"
    ))
}

/// Parse `origin`, enforce the origin shape rules, and require an
/// exact allowlist match on the normalised origin serialisation
/// (`Url::origin().ascii_serialization()`), so equivalent spellings
/// of the same origin match and different ports or hosts never do.
fn parse_allowed_origin(allowed_origins: &[&str], origin: &str) -> Result<Url, CheckoutPopupError> {
    let url = parse_clean_origin(origin)?;
    let wanted = url.origin().ascii_serialization();
    let mut allowlist_has_valid_entry = false;
    for entry in allowed_origins {
        if let Ok(allowed) = parse_clean_origin(entry) {
            allowlist_has_valid_entry = true;
            if allowed.origin().ascii_serialization() == wanted {
                return Ok(url);
            }
        }
    }
    if !allowlist_has_valid_entry {
        return Err(CheckoutPopupError::EmptyAllowlist);
    }
    Err(CheckoutPopupError::OriginNotAllowed)
}

/// Parse `raw` as an origin and enforce the shared shape rules:
/// `https` only, a host, no credentials, no path beyond `/`, no
/// query and no fragment.
fn parse_clean_origin(raw: &str) -> Result<Url, CheckoutPopupError> {
    let url = Url::parse(raw).map_err(|err| CheckoutPopupError::InvalidOrigin(err.to_string()))?;
    if url.scheme() != "https" {
        return Err(CheckoutPopupError::NotHttps);
    }
    if url.host_str().is_none() {
        return Err(CheckoutPopupError::InvalidOrigin(
            "origin has no host".to_string(),
        ));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(CheckoutPopupError::CredentialsInOrigin);
    }
    if url.path() != "/" || url.query().is_some() || url.fragment().is_some() {
        return Err(CheckoutPopupError::OriginHasPathQueryOrFragment);
    }
    Ok(url)
}

/// Escape a value for a double-quoted HTML attribute: `&` first,
/// then `"`, `<` and `>`. URLs built by `url` are already
/// percent-encoded; this is the second, attribute-level barrier.
fn escape_attribute(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '"' => out.push_str("&quot;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(ch),
        }
    }
    out
}

/// Why an embed URL or snippet could not be built. Every variant is
/// a refusal: no snippet is produced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CheckoutPopupError {
    /// The origin text is not a valid address at all.
    InvalidOrigin(String),
    /// The origin is not `https`.
    NotHttps,
    /// The origin embeds a username or password.
    CredentialsInOrigin,
    /// The origin carries a path, query or fragment.
    OriginHasPathQueryOrFragment,
    /// The allowlist had no valid origin entry at all.
    EmptyAllowlist,
    /// The origin is well-formed but not on the allowlist.
    OriginNotAllowed,
    /// The origin cannot take extra path segments.
    OriginNotJoinable,
    /// The invoice id was empty or only whitespace.
    EmptyInvoiceId,
    /// The invoice id carried control characters.
    ControlCharacters,
}

impl fmt::Display for CheckoutPopupError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidOrigin(err) => write!(f, "checkout origin is not an address: {err}"),
            Self::NotHttps => f.write_str("checkout origin must use https"),
            Self::CredentialsInOrigin => f.write_str("checkout origin must not embed credentials"),
            Self::OriginHasPathQueryOrFragment => {
                f.write_str("checkout origin must not carry a path, query or fragment")
            }
            Self::EmptyAllowlist => f.write_str("checkout origin allowlist is empty"),
            Self::OriginNotAllowed => f.write_str("checkout origin is not on the allowlist"),
            Self::OriginNotJoinable => f.write_str("checkout origin cannot take path segments"),
            Self::EmptyInvoiceId => f.write_str("invoice id must not be empty"),
            Self::ControlCharacters => f.write_str("invoice id must not carry control characters"),
        }
    }
}

impl std::error::Error for CheckoutPopupError {}

#[cfg(test)]
mod tests;
