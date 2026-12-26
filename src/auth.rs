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
use secrecy::{ExposeSecret, SecretString};
use sha1::Sha1;
use sha2::Sha256;
use subtle::ConstantTimeEq;
use uuid::Uuid;
use zeroize::Zeroizing;

type HmacSha256 = Hmac<Sha256>;
type HmacSha1 = Hmac<Sha1>;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionClaims {
    pub user_id: Uuid,
    pub tenant_id: Uuid,
    pub email: String,
    pub role: String,
    pub exp: u64,
    /// Refresh-token family this access token belongs to. Revoking the family
    /// (replay/logout) invalidates every access token carrying it. Tokens
    /// minted before issue #30 have no family and are rejected.
    #[serde(default)]
    pub family_id: Option<Uuid>,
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
    if !bool::from(expected.as_bytes().ct_eq(sig_hex.as_bytes())) {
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
        if bool::from(expected.as_bytes().ct_eq(trimmed.as_bytes())) {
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
            family_id: Some(Uuid::new_v4()),
            exp: SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs() + 3600,
        };
        let token = issue_session_token(secret, &claims).unwrap();
        let parsed = verify_session_token(secret, &token).unwrap();
        assert_eq!(parsed.email, "admin@example.com");
        assert!(verify_session_token(b"wrong-secret", &token).is_none());
        assert_eq!(parsed.family_id, claims.family_id);
    }

    #[test]
    fn test_refresh_replay_family_claim_required() {
        // A pre-#30 token (no family_id claim) must not be usable as a session:
        // require_auth rejects family_id=None, so replay revocation cannot be
        // bypassed with an old stateless token.
        let secret = b"0123456789abcdef0123456789abcdef";
        let exp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs() + 3600;
        let payload = serde_json::json!({
            "user_id": Uuid::new_v4(), "tenant_id": Uuid::new_v4(),
            "email": "a@example.com", "role": "root", "exp": exp
        });
        let b64 = URL_SAFE_NO_PAD.encode(serde_json::to_vec(&payload).unwrap());
        let legacy = format!("{b64}.{}", sign_hmac_sha256_hex(secret, b64.as_bytes()));
        let parsed = verify_session_token(secret, &legacy).expect("signature valid");
        assert!(parsed.family_id.is_none(), "legacy token must carry no family");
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

    #[test]
    fn test_auth_rate_limit_enforced() {
        let mut rl = RateLimiter::new(3, 60);
        assert!(rl.allow("login:1.2.3.4", 1000));
        assert!(rl.allow("login:1.2.3.4", 1001));
        assert!(rl.allow("login:1.2.3.4", 1002));
        assert!(!rl.allow("login:1.2.3.4", 1003));
        assert!(rl.allow("login:5.6.7.8", 1003));
        assert!(rl.allow("login:1.2.3.4", 1060));
        // Stale buckets are evicted instead of growing forever.
        let mut rl2 = RateLimiter::new(60, 60);
        for i in 0..10_001 {
            assert!(rl2.allow(&format!("k{i}"), 1000));
        }
        assert!(rl2.allow("fresh", 1000 + 3600));
        assert!(rl2.buckets.len() < 10_001, "stale buckets retained: {}", rl2.buckets.len());
    }

    #[test]
    fn test_totp_disable_requires_current_code() {
        let key = b"node-master-session-secret-32-bytes!";
        let secret_hex = hex::encode(b"12345678901234567890");
        let sealed = seal_secret(key, &secret_hex);
        assert!(sealed.starts_with("enc:v1:"));
        assert_ne!(sealed, secret_hex);
        assert_eq!(open_secret(key, &sealed).unwrap().expose_secret(), secret_hex);
        assert!(open_secret(b"wrong-key", &sealed).is_none());

        let now_step = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs() / 30;
        let code = totp_code_at(b"12345678901234567890", now_step);
        assert!(verify_totp_disable(true, &secret_hex, None, 0).is_none());
        assert!(verify_totp_disable(true, &secret_hex, Some("000000"), 0).is_none());
        assert!(verify_totp_disable(true, &secret_hex, Some(&code), 0).is_some());
    }
}

/// Fixed-window per-key rate limiter protecting auth, setup, TOTP, and API-key endpoints.
#[derive(Debug, Clone)]
pub struct RateLimiter {
    limit: u32,
    window_secs: u64,
    buckets: std::collections::HashMap<String, (u64, u32)>,
}

impl RateLimiter {
    pub fn new(limit: u32, window_secs: u64) -> Self {
        Self {
            limit,
            window_secs: window_secs.max(1),
            buckets: std::collections::HashMap::new(),
        }
    }

    pub fn allow(&mut self, key: &str, now_secs: u64) -> bool {
        let win = now_secs / self.window_secs;
        // Keys are attacker-influenced (emails, token hashes): evict stale
        // windows so the bucket map cannot grow without bound.
        if self.buckets.len() > 10_000 {
            self.buckets.retain(|_, (w, _)| *w >= win.saturating_sub(1));
        }
        let entry = self.buckets.entry(key.to_string()).or_insert((win, 0));
        if entry.0 != win {
            *entry = (win, 0);
        }
        if entry.1 >= self.limit {
            return false;
        }
        entry.1 += 1;
        true
    }
}

/// LEGACY ONLY: encrypts a secret for the pre-C13 sealed-in-database format.
/// New code must store values in the secret provider (`crate::secrets`) and
/// keep only a `secret://` reference in the database. Retained so the
/// startup migration can open (and tests can fabricate) legacy sealed rows.
pub fn seal_secret(master_key: &[u8], plaintext: &str) -> String {
    let mut nonce = [0u8; 16];
    OsRng.fill_bytes(&mut nonce);
    let enc_key = derive_subkey(master_key, b"sweeproute:enc:v1");
    let mac_key = derive_subkey(master_key, b"sweeproute:mac:v1");
    let pt = plaintext.as_bytes();
    let mut ct = Vec::with_capacity(pt.len());
    for (i, chunk) in pt.chunks(32).enumerate() {
        let ks = keystream_block(&enc_key, &nonce, i as u64);
        for (b, k) in chunk.iter().zip(ks.iter()) {
            ct.push(b ^ k);
        }
    }
    let mut mac_input = Vec::with_capacity(16 + ct.len());
    mac_input.extend_from_slice(&nonce);
    mac_input.extend_from_slice(&ct);
    let tag = sign_hmac_sha256_hex(&*mac_key, &mac_input);
    format!("enc:v1:{}:{}:{}", hex::encode(nonce), hex::encode(ct), tag)
}

/// LEGACY ONLY: decrypts a pre-C13 sealed database value during the startup
/// migration into the secret provider. Rejects tampered ciphertexts or wrong keys.
/// Returns the plaintext as a `SecretString` (redacted `Debug`, zeroized
/// on drop); callers must not copy it into a plain `String`.
pub fn open_secret(master_key: &[u8], stored: &str) -> Option<SecretString> {
    if !stored.starts_with("enc:v1:") {
        // Legacy plaintext row compatibility; re-sealed on next write.
        return Some(SecretString::from(stored.to_owned().into_boxed_str()));
    }
    let rest = stored.strip_prefix("enc:v1:")?;
    let mut parts = rest.split(':');
    let nonce_hex = parts.next()?;
    let ct_hex = parts.next()?;
    let tag_hex = parts.next()?;
    if parts.next().is_some() {
        return None;
    }
    let nonce = hex::decode(nonce_hex).ok()?;
    let ct = hex::decode(ct_hex).ok()?;
    let mac_key = derive_subkey(master_key, b"sweeproute:mac:v1");
    let mut mac_input = Vec::with_capacity(nonce.len() + ct.len());
    mac_input.extend_from_slice(&nonce);
    mac_input.extend_from_slice(&ct);
    let expected = sign_hmac_sha256_hex(&*mac_key, &mac_input);
    if !bool::from(expected.as_bytes().ct_eq(tag_hex.as_bytes())) {
        return None;
    }
    let enc_key = derive_subkey(master_key, b"sweeproute:enc:v1");
    let mut pt = Zeroizing::new(Vec::with_capacity(ct.len()));
    for (i, chunk) in ct.chunks(32).enumerate() {
        let ks = keystream_block(&enc_key, &nonce, i as u64);
        for (b, k) in chunk.iter().zip(ks.iter()) {
            pt.push(b ^ k);
        }
    }
    // Move the buffer out of the Zeroizing wrapper: no plaintext copy.
    let bytes = std::mem::take(&mut *pt);
    String::from_utf8(bytes)
        .ok()
        .map(|s| SecretString::from(s.into_boxed_str()))
}

#[cfg(test)]
mod secrecy_tests {
    use super::*;
    use secrecy::ExposeSecret;

    #[test]
    fn test_subtle_constant_time_and_zeroize_redaction() {
        assert!(bool::from(b"abcdef".ct_eq(b"abcdef")));
        assert!(!bool::from(b"abcdef".ct_eq(b"abcdeg")));
        assert!(!bool::from(b"abc".ct_eq(b"abcd")));

        let key = Zeroizing::new(b"node-master-session-secret-32-bytes!".to_vec());
        let plain = "super-secret-webhook-value-99";
        let sealed = seal_secret(&key, plain);
        let redacted = open_secret(&key, &sealed).expect("decrypts cleanly");
        let dbg = format!("{redacted:?}");
        assert!(!dbg.contains(plain), "SecretString Debug MUST NOT leak plaintext: {dbg}");
        assert!(dbg.contains("Secret"), "unexpected Debug: {dbg}");
        assert_eq!(redacted.expose_secret(), plain);
        assert!(open_secret(b"wrong-key", &sealed).is_none());
    }
}

fn derive_subkey(master: &[u8], label: &[u8]) -> Zeroizing<[u8; 32]> {
    let mut mac = HmacSha256::new_from_slice(master).expect("HMAC key");
    mac.update(label);
    let bytes = mac.finalize().into_bytes();
    let mut out = Zeroizing::new([0u8; 32]);
    out.copy_from_slice(&bytes);
    out
}

fn keystream_block(enc_key: &[u8; 32], nonce: &[u8], counter: u64) -> Zeroizing<[u8; 32]> {
    let mut mac = HmacSha256::new_from_slice(enc_key).expect("HMAC key");
    mac.update(nonce);
    mac.update(&counter.to_be_bytes());
    let bytes = mac.finalize().into_bytes();
    let mut out = Zeroizing::new([0u8; 32]);
    out.copy_from_slice(&bytes);
    out
}

/// Requires a fresh valid 6-digit TOTP code before disabling or overwriting an enabled 2FA secret.
pub fn verify_totp_disable(
    totp_enabled: bool,
    secret_hex: &str,
    code: Option<&str>,
    last_step: i64,
) -> Option<i64> {
    if !totp_enabled {
        return Some(last_step);
    }
    verify_totp_hex_step(secret_hex, code?, last_step)
}

