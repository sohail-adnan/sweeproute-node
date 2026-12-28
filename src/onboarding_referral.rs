//! Onboarding referral codes and wallet top-up intents
//! (feature `onboarding-referral`, off by default: no referral
//! types, no top-up types and no behaviour change in a default
//! or minimal build).
//!
//! Scope of this packet is two in-memory record shapes only:
//! a typed, checksummed referral code a merchant can share, and
//! a wallet top-up intent record naming who made it (the maker
//! fields). There is no database write, no API route, no
//! provider call and no money movement here; a top-up intent is
//! a record of intent only, and acting on it belongs to a later
//! packet. The signup flow itself lives in `src/onboarding.rs`
//! (feature `onboarding`); this module does not change it.
//!
//! Libraries: `sha2` (`Sha256` / `Digest`), already always
//! compiled in this node for secret-file fingerprints, supplies
//! the code payload derivation and the checksum — no new
//! dependency and no hand-rolled hash. Merchant ids are `uuid`
//! values, a crate this node already always compiles. Amounts
//! are integer minor units only (`i64`); no float is used.
//!
//! Fail-closed contract: a referral code with a bad shape, a
//! character outside the code alphabet, or a wrong checksum is
//! refused, and a top-up intent with a zero or negative amount,
//! a non-3-letter currency shape, a nil merchant id, or an
//! empty maker field is refused. No record exists on an error.

use std::fmt;

use sha2::{Digest, Sha256};
use uuid::Uuid;

/// Code alphabet: Crockford-style base 32 digits and letters,
/// without `I`, `L`, `O` or `U`, so a copied code is hard to
/// misread. Exactly 32 symbols, one per 5-bit index.
const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// Number of payload characters in a referral code, before the
/// single checksum character.
const PAYLOAD_CHARS: usize = 8;

/// The checksum character for a payload: the first byte of its
/// SHA-256 digest, reduced into the code alphabet.
fn checksum_char(payload: &str) -> char {
    let digest = Sha256::digest(payload.as_bytes());
    char::from(ALPHABET[usize::from(digest[0]) % ALPHABET.len()])
}

fn alphabet_index(byte: u8) -> Option<usize> {
    ALPHABET.iter().position(|symbol| *symbol == byte)
}

/// A validated referral code, in the canonical text shape
/// `SR-<8 payload chars>-<1 checksum char>`, for example
/// `SR-00000000-0`. The only ways to build one are
/// [`ReferralCode::generate`] and [`ReferralCode::parse`], so a
/// value of this type always carries a correct checksum.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ReferralCode {
    text: String,
}

impl ReferralCode {
    /// Generate the referral code for a merchant. The payload is
    /// derived deterministically from the merchant id digest, so
    /// the same merchant always gets the same code and no store
    /// is needed to reproduce it. A nil merchant id is refused:
    /// it would give every unknown merchant one shared code.
    pub fn generate(merchant_id: Uuid) -> Result<Self, OnboardingReferralError> {
        if merchant_id.is_nil() {
            return Err(OnboardingReferralError::NilMerchant);
        }
        let digest = Sha256::digest(merchant_id.as_bytes());
        let mut payload = String::with_capacity(PAYLOAD_CHARS);
        for byte in digest.iter().take(PAYLOAD_CHARS) {
            payload.push(char::from(ALPHABET[usize::from(*byte) % ALPHABET.len()]));
        }
        Ok(Self {
            text: format!("SR-{payload}-{}", checksum_char(&payload)),
        })
    }

    /// Parse and validate a referral code in its canonical shape.
    /// Shape, alphabet and checksum are all checked; any failure
    /// is a refusal and no code value exists.
    pub fn parse(raw: &str) -> Result<Self, OnboardingReferralError> {
        let Some(rest) = raw.strip_prefix("SR-") else {
            return Err(OnboardingReferralError::BadReferralFormat);
        };
        let Some((payload, checksum)) = rest.split_once('-') else {
            return Err(OnboardingReferralError::BadReferralFormat);
        };
        if payload.len() != PAYLOAD_CHARS || checksum.len() != 1 {
            return Err(OnboardingReferralError::BadReferralFormat);
        }
        if payload.bytes().any(|byte| alphabet_index(byte).is_none()) {
            return Err(OnboardingReferralError::BadReferralFormat);
        }
        let checksum_byte = checksum.as_bytes()[0];
        if alphabet_index(checksum_byte).is_none() {
            return Err(OnboardingReferralError::BadReferralFormat);
        }
        if checksum_char(payload) != char::from(checksum_byte) {
            return Err(OnboardingReferralError::BadReferralChecksum);
        }
        Ok(Self {
            text: raw.to_string(),
        })
    }

    /// The canonical referral code text, ready to share.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.text
    }
}

impl fmt::Display for ReferralCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

/// One wallet top-up intent: a record that a maker asked to top
/// up a merchant wallet by a stated amount. It is a record
/// only — constructing one moves no money, calls no provider
/// and writes nothing; settlement belongs to a later packet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TopUpIntent {
    merchant_id: Uuid,
    referral_code: Option<ReferralCode>,
    amount_minor: i64,
    currency: String,
    made_by: String,
    maker_role: String,
    recorded_at_unix: i64,
}

impl TopUpIntent {
    /// Record a top-up intent. Every field is checked first; an
    /// invalid intent is refused and no record exists.
    ///
    /// - `amount_minor`: integer minor units, must be positive.
    /// - `currency`: exactly 3 characters (the ISO code shape).
    /// - `made_by` / `maker_role`: the maker fields — who asked
    ///   for this top-up and in what role; both must be non-empty
    ///   after trimming, and are stored trimmed.
    /// - `recorded_at_unix`: supplied by the caller; this module
    ///   reads no clock.
    pub fn new(
        merchant_id: Uuid,
        referral_code: Option<ReferralCode>,
        amount_minor: i64,
        currency: &str,
        made_by: &str,
        maker_role: &str,
        recorded_at_unix: i64,
    ) -> Result<Self, OnboardingReferralError> {
        if merchant_id.is_nil() {
            return Err(OnboardingReferralError::NilMerchant);
        }
        if amount_minor == 0 {
            return Err(OnboardingReferralError::ZeroTopUpAmount);
        }
        if amount_minor < 0 {
            return Err(OnboardingReferralError::NegativeTopUpAmount { amount_minor });
        }
        if currency.len() != 3 || !currency.bytes().all(|byte| byte.is_ascii_uppercase()) {
            return Err(OnboardingReferralError::InvalidCurrency);
        }
        let made_by = made_by.trim();
        if made_by.is_empty() {
            return Err(OnboardingReferralError::MissingMaker);
        }
        let maker_role = maker_role.trim();
        if maker_role.is_empty() {
            return Err(OnboardingReferralError::MissingMakerRole);
        }
        Ok(Self {
            merchant_id,
            referral_code,
            amount_minor,
            currency: currency.to_string(),
            made_by: made_by.to_string(),
            maker_role: maker_role.to_string(),
            recorded_at_unix,
        })
    }

    /// The merchant whose wallet this intent would top up.
    #[must_use]
    pub fn merchant_id(&self) -> Uuid {
        self.merchant_id
    }

    /// The referral code attached to this intent, if any.
    #[must_use]
    pub fn referral_code(&self) -> Option<&ReferralCode> {
        self.referral_code.as_ref()
    }

    /// The intended top-up amount, in integer minor units.
    #[must_use]
    pub fn amount_minor(&self) -> i64 {
        self.amount_minor
    }

    /// The intended top-up currency code.
    #[must_use]
    pub fn currency(&self) -> &str {
        &self.currency
    }

    /// Maker field: who asked for this top-up.
    #[must_use]
    pub fn made_by(&self) -> &str {
        &self.made_by
    }

    /// Maker field: the role the maker acted in.
    #[must_use]
    pub fn maker_role(&self) -> &str {
        &self.maker_role
    }

    /// When the intent was recorded, as supplied by the caller.
    #[must_use]
    pub fn recorded_at_unix(&self) -> i64 {
        self.recorded_at_unix
    }
}

/// Why a referral code or a top-up intent was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnboardingReferralError {
    /// The merchant id was the nil UUID.
    NilMerchant,
    /// The referral code text did not match the canonical shape
    /// or used a character outside the code alphabet.
    BadReferralFormat,
    /// The referral code checksum character did not match the
    /// checksum computed from its payload.
    BadReferralChecksum,
    /// The top-up amount was zero.
    ZeroTopUpAmount,
    /// The top-up amount was negative.
    NegativeTopUpAmount {
        /// The refused amount, in integer minor units.
        amount_minor: i64,
    },
    /// The currency was not exactly 3 uppercase ASCII letters.
    InvalidCurrency,
    /// The maker identity field was empty.
    MissingMaker,
    /// The maker role field was empty.
    MissingMakerRole,
}

impl fmt::Display for OnboardingReferralError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NilMerchant => f.write_str("merchant id must not be the nil UUID"),
            Self::BadReferralFormat => {
                f.write_str("referral code must have the shape SR-<8 chars>-<checksum>")
            }
            Self::BadReferralChecksum => f.write_str("referral code checksum does not match"),
            Self::ZeroTopUpAmount => f.write_str("top-up amount must not be zero"),
            Self::NegativeTopUpAmount { amount_minor } => {
                write!(f, "top-up amount must not be negative, got {amount_minor}")
            }
            Self::InvalidCurrency => f.write_str("currency must be exactly 3 uppercase letters"),
            Self::MissingMaker => f.write_str("top-up maker identity must not be empty"),
            Self::MissingMakerRole => f.write_str("top-up maker role must not be empty"),
        }
    }
}

impl std::error::Error for OnboardingReferralError {}

#[cfg(test)]
mod tests;
