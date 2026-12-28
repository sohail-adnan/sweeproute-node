/// Secret provider contract. Implementations store values outside the database;
/// callers keep only the returned reference and fingerprint.
///
/// The trait resides in its own module to enforce a clear boundary
/// between library‑only types (e.g., `SecretString`) and the rest of the
/// codebase.
use secrecy::ExposeSecret;
use subtle::ConstantTimeEq;

pub trait SecretProvider: Send + Sync {
    /// Store a secret value under the given name.
    /// Returns the reference and the SHA‑256 fingerprint of the clear value.
    fn put(
        &self,
        name: &str,
        value: &secrecy::SecretString,
    ) -> Result<(crate::secrets::SecretRef, String), String>;

    /// Retrieve the secret value for a reference.
    fn get(&self, reference: &crate::secrets::SecretRef) -> Result<secrecy::SecretString, String>;

    /// Delete the secret referenced by `reference`.
    fn delete(&self, reference: &crate::secrets::SecretRef) -> Result<(), String>;

    /// Verify the fingerprint of a secret.
    fn get_verified(
        &self,
        reference: &crate::secrets::SecretRef,
        expected_fingerprint: &str,
    ) -> Result<secrecy::SecretString, String> {
        let value = self.get(reference)?;
        let fingerprint = crate::secrets::fingerprint_of(value.expose_secret());
        let valid_format = expected_fingerprint.len() == 64
            && expected_fingerprint.bytes().all(|b| b.is_ascii_hexdigit());
        if !valid_format
            || fingerprint
                .as_bytes()
                .ct_eq(expected_fingerprint.as_bytes())
                .unwrap_u8()
                != 1
        {
            return Err(format!(
                "secret {} fingerprint mismatch (fail-closed)",
                reference.as_str()
            ));
        }
        Ok(value)
    }

    /// Convenience: does the secret exist?
    fn exists(&self, reference: &crate::secrets::SecretRef) -> bool {
        self.get(reference).is_ok()
    }
}
