//! x402 agent payments: challenge/response on payment link + invoice.
//! 402 with machine-readable terms, agent pays deposit contract,
//! watcher confirms, exact split unchanged. Replay nonce refused,
//! expired challenge refused, amount/token/chain mismatch refused.
//! No facilitator custody, no private key in node.

use serde::{Deserialize, Serialize};
use std::time::{SystemTime, UNIX_EPOCH};
use uuid::Uuid;

/// x402 challenge payload sent to agent for signature.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct X402Challenge {
    /// Payment ID this challenge is for
    pub payment_id: Uuid,
    /// Unique nonce to prevent replay attacks
    pub nonce: String,
    /// Challenge creation timestamp (Unix seconds)
    pub challenge_ts: i64,
    /// Amount expected (base amount, same as payment)
    pub expected_amount: String,
    /// Token address (same as payment)
    pub token_address: String,
    /// Chain ID (same as payment)
    pub chain_id: u64,
    /// Expiry timestamp for this challenge (Unix seconds)
    pub expires_ts: i64,
}

impl X402Challenge {
    /// Maximum challenge lifetime in seconds (default 15 minutes)
    pub const CHALLENGE_TIMEOUT_SECS: i64 = 900;

    /// Create a new challenge for a payment.
    pub fn new(
        payment_id: Uuid,
        expected_amount: &str,
        token_address: &str,
        chain_id: u64,
    ) -> Self {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap();
        let now_secs = now.as_secs() as i64;
        let now_nanos = now.subsec_nanos() as i64;
        // Include both seconds and nanoseconds for uniqueness
        let nonce = format!("x402_{}_{}_{}", payment_id, now_secs, now_nanos);
        Self {
            payment_id,
            nonce,
            challenge_ts: now_secs,
            expected_amount: expected_amount.to_string(),
            token_address: token_address.to_string(),
            chain_id,
            expires_ts: now_secs + Self::CHALLENGE_TIMEOUT_SECS,
        }
    }

    /// Check if challenge is expired.
    pub fn is_expired(&self) -> bool {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64;
        now > self.expires_ts
    }
}

/// x402 signed response from agent.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct X402Response {
    /// Payment ID being confirmed
    pub payment_id: Uuid,
    /// Original challenge nonce
    pub nonce: String,
    /// Ed25519 signature of the challenge bytes
    pub signature: Vec<u8>,
    /// Agent's public key
    pub public_key: Vec<u8>,
}

impl X402Response {
    /// Verify the signature matches the challenge.
    #[cfg(feature = "x402")]
    pub fn verify(&self, challenge: &X402Challenge) -> Result<bool, X402Error> {
        use ed25519_dalek::{VerifyingKey, Signature, Verifier};

        // Reconstruct challenge bytes for signing
        let challenge_bytes = self.challenge_bytes(challenge)?;

        // Convert Vec<u8> to fixed-size arrays
        let pub_key_array: [u8; 32] = self.public_key
            .as_slice()
            .try_into()
            .map_err(|_| X402Error::InvalidPublicKey)?;
        let sig_array: [u8; 64] = self.signature
            .as_slice()
            .try_into()
            .map_err(|_| X402Error::InvalidSignature)?;

        let public_key = VerifyingKey::from_bytes(&pub_key_array)
            .map_err(|_| X402Error::InvalidPublicKey)?;
        let signature = Signature::from_bytes(&sig_array);

        Ok(public_key.verify(&challenge_bytes, &signature).is_ok())
    }

    #[cfg(feature = "x402")]
    fn challenge_bytes(&self, challenge: &X402Challenge) -> Result<Vec<u8>, X402Error> {
        use serde_json;
        // Serialize challenge deterministically for signing
        let canonical = serde_json::to_vec(challenge)
            .map_err(|_| X402Error::SerializationError)?;
        Ok(canonical)
    }

    #[cfg(not(feature = "x402"))]
    pub fn verify(&self, _challenge: &X402Challenge) -> Result<bool, X402Error> {
        // Feature disabled: always fail verification
        Err(X402Error::FeatureDisabled)
    }
}

/// x402 error types.
#[derive(Debug, Clone)]
pub enum X402Error {
    ChallengeExpired,
    ReplayNonceRefused,
    InvalidSignature,
    InvalidPublicKey,
    PaymentNotFound,
    TermsMismatch,
    FeatureDisabled,
    SerializationError,
}

impl std::fmt::Display for X402Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ChallengeExpired => write!(f, "challenge expired"),
            Self::ReplayNonceRefused => write!(f, "challenge nonce invalid or already used"),
            Self::InvalidSignature => write!(f, "signature verification failed"),
            Self::InvalidPublicKey => write!(f, "public key invalid"),
            Self::PaymentNotFound => write!(f, "payment not found"),
            Self::TermsMismatch => write!(f, "amount/token/chain mismatch"),
            Self::FeatureDisabled => write!(f, "x402 feature disabled"),
            Self::SerializationError => write!(f, "serialization error"),
        }
    }
}

impl std::error::Error for X402Error {}

/// 402 response with machine-readable terms.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct X402TermsResponse {
    /// Payment details
    pub payment_id: Uuid,
    /// Challenge payload
    pub challenge: X402Challenge,
    /// Required terms as machine-readable JSON
    pub terms: serde_json::Value,
    /// Expected deposit address
    pub deposit_address: String,
    /// Expected gross amount (including fees)
    pub gross_amount: String,
    /// Platform fee
    pub platform_fee: String,
    /// Operator fee (if applicable)
    pub operator_fee: String,
    /// Merchant net amount
    pub net_amount: String,
}

mod tests;
