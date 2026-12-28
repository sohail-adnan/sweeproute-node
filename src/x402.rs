//! x402 protocol boundary (feature `x402`, off by default: no
//! types, no header handling and no behaviour change in a default
//! or minimal build).
//!
//! Scope of this packet is the wire boundary only: the shape of
//! the HTTP 402 challenge this node could one day answer, and the
//! shape of the payment header a client sends back. There is no
//! route, no settlement, no signature check and no money movement
//! here — accepting a payment stays with the existing invoice and
//! sweeper path, and fee or split maths stays in
//! `sweeproute-core`. Nothing in this module is wired into the API.
//!
//! No new library: the wire work is `serde` / `serde_json` JSON
//! plus `base64` header coding, all crates this node already
//! always compiles. The module is the protocol mapping glue:
//! field names, the one supported scheme, and fail-closed shape
//! rules (amounts are decimal strings that must parse as a
//! positive integer, address fields must have the EVM text shape,
//! a payment window must open before it closes).
//!
//! Fail-closed contract: a challenge with no payment options, an
//! unsupported scheme, a non-numeric or zero amount, or a payment
//! header that is not base64 JSON of the expected shape is refused
//! with [`X402Error`]; nothing is partially accepted.

use std::fmt;

use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use base64::Engine;
use serde::{Deserialize, Serialize};

/// Header a client returns its x402 payment payload in.
pub const PAYMENT_HEADER: &str = "X-PAYMENT";

/// Header a server answers with the base64 payment requirements.
pub const PAYMENT_RESPONSE_HEADER: &str = "X-PAYMENT-RESPONSE";

/// The only x402 version this boundary speaks.
pub const X402_VERSION: u32 = 1;

/// The only payment scheme this boundary accepts.
pub const EXACT_SCHEME: &str = "exact";

/// One way a client may pay: scheme, network, asset, destination
/// and the largest amount that option accepts, as a decimal string
/// of the asset's smallest unit (the x402 wire shape).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PaymentRequirements {
    /// Payment scheme; only `exact` is accepted here.
    pub scheme: String,
    /// Network name, for example `base-sepolia`.
    pub network: String,
    /// Asset contract address, EVM text shape.
    pub asset: String,
    /// Address the payment goes to, EVM text shape.
    pub pay_to: String,
    /// Largest accepted amount, decimal string, must be positive.
    pub max_amount_required: String,
    /// The protected resource the payment unlocks.
    pub resource: String,
    /// Seconds the payment stays valid for.
    pub max_timeout_seconds: u64,
}

impl PaymentRequirements {
    /// Check one requirements entry against the boundary rules.
    fn validate(&self) -> Result<(), X402Error> {
        if self.scheme != EXACT_SCHEME {
            return Err(X402Error::UnsupportedScheme(self.scheme.clone()));
        }
        if self.network.is_empty() || self.resource.is_empty() {
            return Err(X402Error::EmptyField);
        }
        check_amount(&self.max_amount_required)?;
        check_address_shape(&self.asset)?;
        check_address_shape(&self.pay_to)?;
        if self.max_timeout_seconds == 0 {
            return Err(X402Error::ZeroTimeout);
        }
        Ok(())
    }
}

/// The HTTP 402 challenge body: the x402 version, the payment
/// options on offer, and an optional human-readable error note.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PaymentRequiredChallenge {
    /// Protocol version; only [`X402_VERSION`] is accepted.
    pub x402_version: u32,
    /// Payment options; at least one, each valid on its own.
    pub accepts: Vec<PaymentRequirements>,
    /// Optional note explaining why payment is required.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl PaymentRequiredChallenge {
    /// Build a validated challenge from payment options.
    pub fn new(
        accepts: Vec<PaymentRequirements>,
        error: Option<String>,
    ) -> Result<Self, X402Error> {
        let challenge = Self {
            x402_version: X402_VERSION,
            accepts,
            error,
        };
        challenge.validate()?;
        Ok(challenge)
    }

    /// Parse a challenge from its JSON wire form, then validate it.
    pub fn from_json(raw: &str) -> Result<Self, X402Error> {
        let challenge: Self =
            serde_json::from_str(raw).map_err(|err| X402Error::BadJson(err.to_string()))?;
        challenge.validate()?;
        Ok(challenge)
    }

    /// Render the challenge in its JSON wire form.
    pub fn to_json(&self) -> Result<String, X402Error> {
        serde_json::to_string(self).map_err(|err| X402Error::BadJson(err.to_string()))
    }

    fn validate(&self) -> Result<(), X402Error> {
        if self.x402_version != X402_VERSION {
            return Err(X402Error::UnsupportedVersion(self.x402_version));
        }
        if self.accepts.is_empty() {
            return Err(X402Error::NoPaymentOptions);
        }
        for option in &self.accepts {
            option.validate()?;
        }
        Ok(())
    }
}

/// The signed-authorization body of an `exact` scheme payment:
/// who pays, who is paid, how much, and the validity window.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TransferAuthorization {
    /// Payer address, EVM text shape.
    pub from: String,
    /// Payee address, EVM text shape.
    pub to: String,
    /// Amount, decimal string, must be positive.
    pub value: String,
    /// Unix seconds the payment becomes valid at.
    pub valid_after: String,
    /// Unix seconds the payment stops being valid at.
    pub valid_before: String,
    /// Random nonce text, must not be empty.
    pub nonce: String,
}

/// The payload inside an `exact` scheme payment: the signature
/// text plus the authorization it signs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExactPaymentBody {
    /// Signature text, must not be empty. This boundary checks
    /// shape only; signature verification is not in this packet.
    pub signature: String,
    /// The transfer authorization the signature covers.
    pub authorization: TransferAuthorization,
}

/// A decoded payment header: the scheme and network the client
/// chose, plus the payment body.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaymentPayload {
    /// Protocol version; only [`X402_VERSION`] is accepted.
    #[serde(rename = "x402Version")]
    pub x402_version: u32,
    /// Payment scheme; only `exact` is accepted here.
    pub scheme: String,
    /// Network the client pays on.
    pub network: String,
    /// The payment body for the chosen scheme.
    pub payload: ExactPaymentBody,
}

impl PaymentPayload {
    /// Check one decoded payload against the boundary rules.
    fn validate(&self) -> Result<(), X402Error> {
        if self.x402_version != X402_VERSION {
            return Err(X402Error::UnsupportedVersion(self.x402_version));
        }
        if self.scheme != EXACT_SCHEME {
            return Err(X402Error::UnsupportedScheme(self.scheme.clone()));
        }
        if self.network.is_empty() {
            return Err(X402Error::EmptyField);
        }
        let body = &self.payload;
        if body.signature.is_empty() || body.authorization.nonce.is_empty() {
            return Err(X402Error::EmptyField);
        }
        check_address_shape(&body.authorization.from)?;
        check_address_shape(&body.authorization.to)?;
        check_amount(&body.authorization.value)?;
        let opens = parse_unix(&body.authorization.valid_after)?;
        let closes = parse_unix(&body.authorization.valid_before)?;
        if opens >= closes {
            return Err(X402Error::BadValidityWindow);
        }
        Ok(())
    }
}

/// Decode a payment header value: base64 JSON, then validate.
pub fn decode_payment_header(raw: &str) -> Result<PaymentPayload, X402Error> {
    let bytes = BASE64_STANDARD
        .decode(raw.trim())
        .map_err(|err| X402Error::BadBase64(err.to_string()))?;
    let payload: PaymentPayload =
        serde_json::from_slice(&bytes).map_err(|err| X402Error::BadJson(err.to_string()))?;
    payload.validate()?;
    Ok(payload)
}

/// Encode a payment payload into its header form: validate first,
/// then JSON, then base64.
pub fn encode_payment_header(payload: &PaymentPayload) -> Result<String, X402Error> {
    payload.validate()?;
    let json = serde_json::to_vec(payload).map_err(|err| X402Error::BadJson(err.to_string()))?;
    Ok(BASE64_STANDARD.encode(json))
}

/// Amounts on the wire are decimal strings of the smallest unit;
/// only a positive integer is a payable amount.
fn check_amount(text: &str) -> Result<(), X402Error> {
    match text.parse::<u128>() {
        Ok(0) | Err(_) => Err(X402Error::BadAmount(text.to_string())),
        Ok(_) => Ok(()),
    }
}

/// Unix-second fields are decimal strings too.
fn parse_unix(text: &str) -> Result<u64, X402Error> {
    text.parse::<u64>()
        .map_err(|_| X402Error::BadAmount(text.to_string()))
}

/// Address fields must have the EVM text shape: `0x` plus exactly
/// 40 hex characters. Shape only — no derivation, no checksum
/// maths; identity maths stays in `sweeproute-core`.
fn check_address_shape(text: &str) -> Result<(), X402Error> {
    let hex = text.strip_prefix("0x").ok_or(X402Error::BadAddress)?;
    if hex.len() == 40 && hex.chars().all(|c| c.is_ascii_hexdigit()) {
        Ok(())
    } else {
        Err(X402Error::BadAddress)
    }
}

/// Why an x402 wire value was refused. Every variant is a refusal:
/// nothing is partially accepted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum X402Error {
    /// The header value was not valid base64.
    BadBase64(String),
    /// The decoded value was not JSON of the expected shape.
    BadJson(String),
    /// The protocol version is not the one this boundary speaks.
    UnsupportedVersion(u32),
    /// The payment scheme is not `exact`.
    UnsupportedScheme(String),
    /// A challenge offered no payment options at all.
    NoPaymentOptions,
    /// A required text field was empty.
    EmptyField,
    /// An amount was not a positive decimal integer.
    BadAmount(String),
    /// An address field did not have the EVM text shape.
    BadAddress,
    /// The payment window opens at or after it closes.
    BadValidityWindow,
    /// A requirements entry allowed zero seconds to pay.
    ZeroTimeout,
}

impl fmt::Display for X402Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BadBase64(err) => write!(f, "x402 payment header is not base64: {err}"),
            Self::BadJson(err) => write!(f, "x402 wire value is not the expected JSON: {err}"),
            Self::UnsupportedVersion(version) => {
                write!(f, "unsupported x402 version: {version}")
            }
            Self::UnsupportedScheme(scheme) => write!(f, "unsupported x402 scheme: {scheme}"),
            Self::NoPaymentOptions => f.write_str("x402 challenge offers no payment options"),
            Self::EmptyField => f.write_str("x402 wire value has an empty required field"),
            Self::BadAmount(text) => {
                write!(f, "x402 amount is not a positive decimal integer: {text:?}")
            }
            Self::BadAddress => f.write_str("x402 address field has the wrong shape"),
            Self::BadValidityWindow => {
                f.write_str("x402 payment window opens at or after it closes")
            }
            Self::ZeroTimeout => f.write_str("x402 payment option allows zero seconds to pay"),
        }
    }
}

impl std::error::Error for X402Error {}

#[cfg(test)]
mod tests;
