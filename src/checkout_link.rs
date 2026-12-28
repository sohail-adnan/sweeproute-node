//! Hosted payment link builder (feature `checkout`, off by default:
//! no link builder, no `url` dependency and no behaviour change in a
//! default or minimal build).
//!
//! Scope of this packet is the hosted payment link only: given the
//! operator's public base address and a payment id, build the one
//! canonical address a customer opens to pay. There is no checkout
//! page, template or QR rendering here — the invoice feature already
//! owns QR codes, and hosted pages are a separate packet.
//!
//! Library: `url =2.5.9` (MIT OR Apache-2.0), already in the tree as
//! the `chains-alloy` dependency. Parsing, joining and segment
//! handling are entirely the library's; this module is thin glue
//! only — fail-closed shape rules around the library call. Payment
//! ids are `uuid` values, a crate this node already always compiles.
//!
//! Fail-closed contract: the base must be a plain `https` address
//! with no embedded credentials, query or fragment, and the payment
//! id must not be the nil UUID. Anything else is refused before a
//! link exists, so a malformed or credential-carrying base can never
//! leak into a customer-facing link.

use std::fmt;

use url::Url;
use uuid::Uuid;

/// A validated hosted payment link. The only way to build one is
/// [`HostedPaymentLink::new`] or [`HostedPaymentLink::parse`], so a
/// value of this type always has the canonical shape.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostedPaymentLink {
    url: Url,
    payment_id: Uuid,
}

impl HostedPaymentLink {
    /// Build the hosted payment link for `payment_id` under `base`.
    ///
    /// The link is `base` plus the two path segments `pay` and the
    /// payment id, for example
    /// `https://pay.example.com/pay/00000000-0000-0000-0000-000000000001`.
    /// A base that already carries a path keeps it as a prefix.
    pub fn new(base: &str, payment_id: Uuid) -> Result<Self, CheckoutLinkError> {
        if payment_id.is_nil() {
            return Err(CheckoutLinkError::NilPaymentId);
        }
        let mut url = parse_clean_base(base)?;
        {
            let mut segments = url
                .path_segments_mut()
                .map_err(|()| CheckoutLinkError::BaseNotJoinable)?;
            segments
                .pop_if_empty()
                .push("pay")
                .push(&payment_id.to_string());
        }
        Ok(Self { url, payment_id })
    }

    /// Parse and validate a hosted payment link in its canonical
    /// shape. The last two path segments must be `pay` and a UUID;
    /// every base rule from [`HostedPaymentLink::new`] applies too.
    pub fn parse(raw: &str) -> Result<Self, CheckoutLinkError> {
        let url = parse_clean_base(raw)?;
        let mut segments = url
            .path_segments()
            .ok_or(CheckoutLinkError::BaseNotJoinable)?;
        let tail: Vec<&str> = segments.by_ref().collect();
        let (marker, id_text) = match tail.as_slice() {
            [.., marker, id_text] => (*marker, *id_text),
            _ => return Err(CheckoutLinkError::BadLinkShape),
        };
        if marker != "pay" {
            return Err(CheckoutLinkError::BadLinkShape);
        }
        let payment_id = Uuid::parse_str(id_text).map_err(|_| CheckoutLinkError::BadLinkShape)?;
        if payment_id.is_nil() {
            return Err(CheckoutLinkError::NilPaymentId);
        }
        Ok(Self { url, payment_id })
    }

    /// The full hosted payment link text, ready to hand to a customer.
    #[must_use]
    pub fn as_str(&self) -> &str {
        self.url.as_str()
    }

    /// The payment id this link pays.
    #[must_use]
    pub fn payment_id(&self) -> Uuid {
        self.payment_id
    }
}

/// Parse `raw` as a base address and enforce the shared shape rules:
/// `https` only, no credentials, no query, no fragment.
fn parse_clean_base(raw: &str) -> Result<Url, CheckoutLinkError> {
    let url = Url::parse(raw).map_err(|err| CheckoutLinkError::InvalidBase(err.to_string()))?;
    if url.scheme() != "https" {
        return Err(CheckoutLinkError::NotHttps);
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(CheckoutLinkError::CredentialsInBase);
    }
    if url.query().is_some() || url.fragment().is_some() {
        return Err(CheckoutLinkError::BaseHasQueryOrFragment);
    }
    Ok(url)
}

/// Why a hosted payment link could not be built or parsed. Every
/// variant is a refusal: no link is produced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CheckoutLinkError {
    /// The base text is not a valid address at all.
    InvalidBase(String),
    /// The base is not `https`.
    NotHttps,
    /// The base embeds a username or password.
    CredentialsInBase,
    /// The base carries a query string or a fragment.
    BaseHasQueryOrFragment,
    /// The base cannot take extra path segments.
    BaseNotJoinable,
    /// The payment id was the nil UUID.
    NilPaymentId,
    /// A parsed link did not end in `pay/<uuid>`.
    BadLinkShape,
}

impl fmt::Display for CheckoutLinkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidBase(err) => write!(f, "hosted payment base is not an address: {err}"),
            Self::NotHttps => f.write_str("hosted payment base must use https"),
            Self::CredentialsInBase => {
                f.write_str("hosted payment base must not embed credentials")
            }
            Self::BaseHasQueryOrFragment => {
                f.write_str("hosted payment base must not carry a query or fragment")
            }
            Self::BaseNotJoinable => f.write_str("hosted payment base cannot take path segments"),
            Self::NilPaymentId => f.write_str("payment id must not be the nil UUID"),
            Self::BadLinkShape => f.write_str("hosted payment link must end in pay/<uuid>"),
        }
    }
}

impl std::error::Error for CheckoutLinkError {}

#[cfg(test)]
mod tests;
