# Secret manager (operator node)

One rule: secret values never live in PostgreSQL, in code, or in logs.
The database and configuration hold only `secret://file/<name>`
references plus a SHA-256 fingerprint. Values live in the encrypted
file secret provider (`src/secrets.rs`, XChaCha20-Poly1305, native
RustCrypto), one `0600` file per secret in a `0700` directory, each
ciphertext bound to its reference name as associated data so files
cannot be swapped between secrets. The binding secrets standard is
`docs/SECRETS.md`; this file is the node operator guide.

## Master key (bootstrap)

The provider needs one master key, supplied exactly one of:

- `SECRET_MASTER_KEY_FILE` — path to a `0600` file holding the key
  (the container entrypoint generates `/data/.secret_master_key` on
  first boot, outside the secret directory), or
- `SECRET_MASTER_KEY` — the key value itself (platform secret store).

No master key means startup fails closed. A copy of the secret
directory without the master key decrypts nothing. Back the master
key up only inside the encrypted archive below, separately from
database backups; losing it and every archive loses every stored
secret (TOTP seeds, webhook secrets, referenced configuration).

## Inventory

`tests/secret_inventory_gate.rs` fails the build if a new
secret-bearing environment variable or legacy value column appears
without being classified here and put behind a reference.

| Variable | Handling |
| --- | --- |
| `DATABASE_URL` | reference: `DATABASE_URL_REF=secret://file/database-url`, or the value itself may be a reference |
| `SESSION_SECRET` | reference (`SESSION_SECRET_REF`) |
| `SETUP_TOKEN` | reference (`SETUP_TOKEN_REF`); burned (deleted from the provider) after first setup, and after any setup attempt once a root exists |
| `RELAYER_AUTH_TOKEN` | reference (`RELAYER_AUTH_TOKEN_REF`) |
| `BASE_RPC_URL`, `BASE_SEPOLIA_RPC_URL`, `BSC_RPC_URL`, `BSC_TESTNET_RPC_URL` | reference (`<VAR>_REF`); RPC URLs may embed API keys |
| `SECRET_MASTER_KEY`, `SECRET_MASTER_KEY_FILE`, `SECRET_MASTER_KEY_OLD`, `SECRET_MASTER_KEY_OLD_FILE` | bootstrap / rotation window, see above |
| `OPERATOR_KEY_SECRET_REF` | reference only; plaintext key refused (C29) |
| `CLOUD_CONFIG_PUBLIC_KEY_HEX` | public key only, not a secret |
| `BASE_MAINNET_TOKEN`, `BSC_MAINNET_TOKEN` | public mainnet token address pins (C31); must equal the `sweeproute-core` pinned addresses or startup fails closed; not secret values |
| `SECRET_PROVIDER` | provider selection; only compiled-in `encrypted-file` may be named |
| `SECRET_BACKUP_PASSPHRASE_FILE` | owner-only passphrase file for the encrypted backup tool |
| `SECRET_BACKUP_AGE_RECIPIENT` | age public key (`age1...`), not a secret; age backup tool only |
| `SECRET_BACKUP_AGE_IDENTITY_FILE` | owner-only age identity file; age restore tool only |
| `SECRET_ROTATION_MAX_AGE_DAYS` | rotation-due warning age (default 90), names only in logs |
| `SECRET_DIR` | directory path only, holds no value itself |
| `OPERATOR_API_KEY`, `OPERATOR_BEARER` | tool-only testnet proof credentials (`scripts/cloud_outage_proof.py`); supplied in the operator shell, never read by the node |

A plain (non-reference) value is still accepted as a one-time import
path so existing deployments keep booting; move each value into the
provider and switch to the `_REF` form, then remove the plain value
from the environment.

Database columns: `users.totp_secret_ref`, `users.totp_pending_secret_ref`
and `projects.webhook_secret_ref` hold references only. Passwords,
API keys and refresh tokens are stored only as hashes. The legacy
sealed-value columns were dropped by migration `0010`, which fails
closed if unmigrated values remain (run the previous release first so
its startup migration moves and wipes them).

## Rotation

- One secret value: `put` the new value under the same name, verify
  read-back by fingerprint, and store the new fingerprint next to the
  unchanged reference.
- Master key: set the new key as `SECRET_MASTER_KEY_FILE` (or
  `SECRET_MASTER_KEY`) and the old key as `SECRET_MASTER_KEY_OLD_FILE`
  (or `SECRET_MASTER_KEY_OLD`), restart once: startup re-encrypts
  every secret under the new key and verifies each one. Then remove
  the old key from the environment and restart again.
- `canary()` proves the provider end to end: it stores a random
  canary, verifies the file bytes do not contain it, reads it back by
  fingerprint, and deletes it. Run it after any rotation or restore.

## Migration from plaintext files

Providers before this change stored plaintext `0600` files. The
encrypted provider reads a plaintext file once, re-encrypts it in
place, and fails closed if it cannot. `migrate_plaintext_files()`
does the same for the whole directory up front.

## Expiry and rotation-due

Each stored secret carries authenticated metadata inside its
ciphertext (created time, optional expiry). Reading an expired secret
fails closed. At startup the node warns, by name only, about secrets
older than `SECRET_ROTATION_MAX_AGE_DAYS` (default 90), expired
secrets, and unreadable entries. Legacy entries with no metadata
count as rotation-due until rewritten.

## Bad-entry isolation

One corrupt, tampered or symlinked entry never blocks the others:
migration, master-key rotation, rotation-due reporting and backup
process every readable secret and report bad entries by name only.
Startup still fails closed when migration reports bad entries.

## Permissions and symlinks

The secret directory must be a real `0700` directory, never a symlink.
Secret files and master-key/passphrase files must be regular,
owner-only (`0600`) files and are opened without following symlinks;
a world-readable or symlinked file is refused, not read. Writes are
atomic (unpredictable temp file, `0600`, rename, directory sync).

## Provider flag

The encrypted-file provider is the Cargo feature
`encrypted-file-secrets` (on by default; its XChaCha20-Poly1305
dependency leaves the build when off). `SECRET_PROVIDER` may only name
`encrypted-file`; naming plaintext, vault, kms, any unknown provider,
or the encrypted provider in a build without the feature fails
startup closed. Runtime configuration can never enable an absent
provider.

An optional OpenBao provider exists behind the default-off Cargo
feature `secret-openbao` (maintained `openbao-sdk`, KV v2). In those
builds `SECRET_PROVIDER` may also name `openbao`; its configuration
is `OPENBAO_ADDR` plus the provider token `OPENBAO_TOKEN` (aliases
`BAO_TOKEN`, `VAULT_TOKEN`) and `OPENBAO_MOUNT`. TLS verification is
always on and `OPENBAO_SKIP_VERIFY` is rejected. Note the binding
gap: `NodeState` still holds the concrete encrypted-file provider,
so naming `openbao` passes selection validation but the node does
not yet serve secrets from OpenBao; that needs a trait-object
refactor of `NodeState`.


## Encrypted backup and restore

Database backups (`docker/backup.sh`) contain references and
fingerprints only, never secret values, and never the master key.
Back up the secrets separately with the encrypted archive tool:

    SECRET_BACKUP_PASSPHRASE_FILE=/path/to/0600-passphrase \
      sweeproute-node secret-backup /path/to/secrets.srbk
    SECRET_BACKUP_PASSPHRASE_FILE=/path/to/0600-passphrase \
      sweeproute-node secret-restore /path/to/secrets.srbk

The archive seals the master key and every readable entry's
ciphertext under the passphrase (Argon2id + XChaCha20-Poly1305,
archive written `0600`, never overwritten). It contains no plain
value and no plain master key. Restore decrypts entries with the
archived master and re-encrypts them under the current master,
preserving expiry metadata and isolating bad entries by name. Run
the canary (normal startup) after any restore. Losing both the master
key and every backup archive loses every stored secret.

## Age-encrypted backup (opt-in feature)

Builds with `--features secret-backup-age` (default off; runtime
configuration can never enable an absent module) add two operator
tools that wrap the passphrase archive above in an age X25519
envelope, so the backup can be stored where only the identity
holder can open it:

    SECRET_BACKUP_PASSPHRASE_FILE=/path/to/0600-passphrase \
    SECRET_BACKUP_AGE_RECIPIENT=age1... \
      sweeproute-node secret-backup-age /path/to/secrets.srbk.age
    SECRET_BACKUP_PASSPHRASE_FILE=/path/to/0600-passphrase \
    SECRET_BACKUP_AGE_IDENTITY_FILE=/path/to/0600-identity \
      sweeproute-node secret-restore-age /path/to/secrets.srbk.age

The recipient is a public key and may be a plain environment value.
The identity file must be a regular owner-only (`0600`) file and is
opened without following symlinks; a symlinked or group/world-readable
identity is refused. The age file is written `0600` and never
overwritten. Both the passphrase and the age identity are required to
restore. The `age` crate is pinned exactly (`=0.11.5`, MIT OR
Apache-2.0, default features off) because the 0.12 line adds 63 lock
packages for post-quantum support this X25519-only use does not need;
0.11.1 adds 42 (its i18n dependencies are unconditional) and older
releases are yanked. The crate is absent from default builds.
