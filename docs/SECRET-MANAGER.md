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
key up separately from the secret directory and from database backups;
losing it loses every stored secret (TOTP seeds, webhook secrets,
referenced configuration).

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
