//! Authentication, RBAC, HMAC session/webhook signing, and self-hosted RFC 6238 TOTP 2FA.

use std::time::{SystemTime, UNIX_EPOCH};

use argon2::{
    password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString},
    Argon2,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use hmac::{Hmac, Mac};
use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};
use sha1::Sha1;
use sha2::Sha256;
use uuid::Uuid;

type HmacSha256 = Hmac<Sha256>;
type HmacSha1 = Hmac<Sha1>;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionClaims {
    pub user_id: Uuid,
    pub tenant_id: Uuid,
    pub email: String,
    pub role: String,
    pub exp: u64,
}

pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b.iter()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

pub fn hash_password(password: &str) -> Result<String, String> {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|e| format!("password hash error: {e}"))
}

pub fn verify_password(password: &str, hash: &str) -> bool {
    let parsed = match PasswordHash::new(hash) {
        Ok(p) => p,
        Err(_) => return false,
    };
    Argon2::default()
        .verify_password(password.as_bytes(), &parsed)
        .is_ok()
}

pub fn random_hex(bytes_len: usize) -> String {
    let mut buf = vec![0u8; bytes_len];
    OsRng.fill_bytes(&mut buf);
    hex::encode(buf)
}

pub fn sha256_hex(input: &str) -> String {
    use sha2::Digest;
    let digest = Sha256::digest(input.as_bytes());
    hex::encode(digest)
}

pub fn sign_hmac_sha256_hex(secret: &[u8], payload: &[u8]) -> String {
    let mut mac = HmacSha256::new_from_slice(secret).expect("HMAC key accepts any size");
    mac.update(payload);
    hex::encode(mac.finalize().into_bytes())
}

pub fn issue_session_token(secret: &[u8], claims: &SessionClaims) -> Result<String, String> {
    let json = serde_json::to_vec(claims).map_err(|e| e.to_string())?;
    let payload_b64 = URL_SAFE_NO_PAD.encode(json);
    let sig_hex = sign_hmac_sha256_hex(secret, payload_b64.as_bytes());
    Ok(format!("{payload_b64}.{sig_hex}"))
}

pub fn verify_session_token(secret: &[u8], token: &str) -> Option<SessionClaims> {
    let (payload_b64, sig_hex) = token.split_once('.')?;
    let expected = sign_hmac_sha256_hex(secret, payload_b64.as_bytes());
    if !constant_time_eq(expected.as_bytes(), sig_hex.as_bytes()) {
        return None;
    }
    let decoded = URL_SAFE_NO_PAD.decode(payload_b64).ok()?;
    let claims: SessionClaims = serde_json::from_slice(&decoded).ok()?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs();
    if claims.exp < now {
        return None;
    }
    Some(claims)
}

/// Computes a 6-digit RFC 6238 TOTP code for `secret` at Unix time step `counter`.
pub fn totp_code_at(secret: &[u8], counter: u64) -> String {
    let mut mac = HmacSha1::new_from_slice(secret).expect("HMAC-SHA1 accepts any key size");
    mac.update(&counter.to_be_bytes());
    let digest = mac.finalize().into_bytes();
    let offset = (digest[19] & 0x0f) as usize;
    let bin = ((u32::from(digest[offset] & 0x7f)) << 24)
        | (u32::from(digest[offset + 1]) << 16)
        | (u32::from(digest[offset + 2]) << 8)
        | u32::from(digest[offset + 3]);
    format!("{:06}", bin % 1_000_000)
}

/// Encodes raw bytes as RFC 4648 Base32 (no padding) for standard authenticator apps.
pub fn encode_base32_nopad(bytes: &[u8]) -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
    let mut out = String::new();
    let mut buffer: u32 = 0;
    let mut bits_left = 0;
    for &b in bytes {
        buffer = (buffer << 8) | u32::from(b);
        bits_left += 8;
        while bits_left >= 5 {
            bits_left -= 5;
            out.push(ALPHABET[((buffer >> bits_left) & 0x1f) as usize] as char);
        }
    }
    if bits_left > 0 {
        out.push(ALPHABET[((buffer << (5 - bits_left)) & 0x1f) as usize] as char);
    }
    out
}

pub fn can_manage_projects(role: &str) -> bool {
    matches!(role, "root" | "operator_admin" | "merchant_admin")
}

pub fn can_create_invoices(role: &str) -> bool {
    matches!(role, "root" | "operator_admin" | "merchant_admin" | "project_lead")
}

/// Verifies a 6-digit TOTP code and returns the matched 30s time step for replay prevention.
pub fn verify_totp_hex_step(secret_hex: &str, code: &str, last_step: i64) -> Option<i64> {
    let secret = hex::decode(secret_hex).ok()?;
    let trimmed = code.trim();
    if trimmed.len() != 6 || !trimmed.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs() / 30;
    for delta in [-1i64, 0, 1] {
        let step = (now as i64 + delta).max(0);
        if step <= last_step {
            continue; // reject replay of an already-used step!
        }
        let expected = totp_code_at(&secret, step as u64);
        if constant_time_eq(expected.as_bytes(), trimmed.as_bytes()) {
            return Some(step);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn password_and_session_roundtrip() {
        let hash = hash_password("correct-horse-battery").unwrap();
        assert!(verify_password("correct-horse-battery", &hash));
        assert!(!verify_password("wrong", &hash));

        let secret = b"0123456789abcdef0123456789abcdef";
        let claims = SessionClaims {
            user_id: Uuid::new_v4(),
            tenant_id: Uuid::new_v4(),
            email: "admin@example.com".to_string(),
            role: "root".to_string(),
            exp: SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs() + 3600,
        };
        let token = issue_session_token(secret, &claims).unwrap();
        let parsed = verify_session_token(secret, &token).unwrap();
        assert_eq!(parsed.email, "admin@example.com");
        assert!(verify_session_token(b"wrong-secret", &token).is_none());
    }

    #[test]
    fn rfc6238_totp_sha1_vector() {
        // RFC 6238 test secret "12345678901234567890", T=59 => step 1 => 287082
        let code = totp_code_at(b"12345678901234567890", 1);
        assert_eq!(code, "287082");
    }

    #[test]
    fn totp_replay_is_rejected() {
        let secret = b"12345678901234567890";
        let secret_hex = hex::encode(secret);
        let now_step = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs() / 30;
        let code = totp_code_at(secret, now_step);
        let matched = verify_totp_hex_step(&secret_hex, &code, 0).expect("first use accepted");
        assert!(verify_totp_hex_step(&secret_hex, &code, matched).is_none(), "replayed step must be rejected");
    }
}
