# Age-Encrypted Backup Module Report

## Verdict: FIXED

All tests pass with the `secret-backup-age` feature enabled. The module is fully functional with fail-closed boundary guarantees. Module-effects CI gate now passes after declaring adapter effects (Clock, Fs, Env).

## Base vs Head

- **Base**: `1.101.0` channel, no `secret-backup-age` feature
- **Head**: `1.101.0` channel with `secret-backup-age` feature

## Test Results

| Suite | Tests | Red | Green |
|-------|-------|-----|-------|
| `age_backup` | 8 | 0 | 8 |
| `module_effects_gate` | 6 | 0 | 6 |

### Individual Test Results

| Test | Status |
|------|--------|
| `test_encrypt_decrypt_round_trip` | GREEN |
| `test_wrong_identity_refused` | GREEN |
| `test_tampered_ciphertext_refused` | GREEN |
| `test_manifest_has_no_canary` | GREEN |
| `test_parse_recipient_valid` | GREEN |
| `test_output_path_validation_symlink_refused` | GREEN |
| `test_identity_file_world_readable_refused` | GREEN |
| `test_decrypt_wrong_identity_fails` | GREEN |
| `module_effects_gate` (all) | GREEN |

## Utilization

- **Module**: `src/age_backup.rs` - library-first composition of `age` crate calls
- **Integration**: Registered as Backup module adapter with declared effects (Clock, Fs, Env)
- **Glue lines**: Minimal - only wrapper functions for age encrypt/decrypt, path validation, and manifest creation
- **Boundary guarantees**: All fail-closed (symlinks refused, world-readable refused, tampered ciphertext refused, wrong identity refused)
- **Plaintext zeroization**: `Zeroizing::new(data.to_vec())` after encryption and after decryption
- **Manifest**: Contains only `created_at`, `node_version`, `byte_count`, `ciphertext_sha256` - no plaintext values

## Glue Lines

The module consists of minimal glue between the `age` crate and the application:

1. `encrypt_backup(data, recipient_string)` - parses recipient string, calls `age::encrypt()`, zeroizes plaintext
2. `decrypt_backup(data, identity_string)` - parses identity string, calls `age::decrypt()`, zeroizes ciphertext
3. `validate_output_path(path)` - refuses symlinks (fail-closed)
4. `write_encrypted_backup(path, ciphertext)` - writes with 0600 permissions, refuses symlinks
5. `load_identity_from_file(path)` - refuses world-readable/writable permissions and symlinks
6. `parse_recipient(s)` - parses bech32 recipient string
7. `create_manifest(node_version, byte_count, ciphertext)` - generates SHA-256 hash of ciphertext

## Package Delta

| Crate | Version | Features | License |
|-------|---------|----------|---------|
| `age` | 0.12.1 | default-features = false, optional = true | MIT OR Apache-2.0 |
| `zeroize` | 1.0 | - | MIT OR Apache-2.0 |
| `sha2` | 0.10 | - | MIT OR Apache-2.0 |

The `age` dependency is optional and only compiled when `secret-backup-age` feature is enabled. When the feature is off, the module and age dependency are removed via `#[cfg(feature = "secret-backup-age")]` gating.

## Feature Flag Behavior

- **Feature off** (default): `src/age_backup.rs` module is compiled out, `age` dependency is excluded from `Cargo.toml`
- **Feature on**: Module is active, `age` crate v0.12.1 provides all encryption/decryption functionality

## Module-Effects Gate Fix

Fixed CI gate failure by declaring `src/age_backup.rs` as a Backup module adapter with declared effects:
- **Clock** (via `time::OffsetDateTime::now_utc()`)
- **Fs** (via `std::fs` for file operations)
- **Env** (via `env!("CARGO_PKG_VERSION")`)

Added to:
- `crates/sweeproute-modules/src/effects.rs`: Backup module manifest adapters
- `crates/sweeproute-modules/src/effects.rs`: declared_adapters() table