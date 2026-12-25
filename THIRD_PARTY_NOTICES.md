# Third-Party Open-Source Notices

`sweeproute-node` bundles and links open-source components governed by their
respective licenses:

## Rust Crate Dependencies
All Rust dependencies are checked via `cargo deny check licenses` against the
permissive allowlist in `deny.toml` (MIT, Apache-2.0, BSD-2/3-Clause, ISC,
Unicode-3.0, Zlib, CDLA-Permissive-2.0). Zero GPL, AGPL, or SSPL Rust crates
are linked.

## Container Runtime Components (`Dockerfile`)
The Debian `bookworm-slim` container image installs the following packages:

- **PostgreSQL** (`postgresql`) — PostgreSQL License (permissive).
- **Valkey / Redis** (`valkey-server` or `redis-server` fallback) —
  BSD-3-Clause license (Valkey / Redis 7.0.x in Debian bookworm). Note: confirm
  the exact installed package version and license notice if upgrading base
  images (avoid RSALv2/SSPL Redis 7.4+).
- **tini** (`tini`) — MIT License.
- **OpenSSL** (`openssl`), **CA certificates** (`ca-certificates`),
  **procps** (`procps`), **Debian base system** — subject to their respective
  Debian `/usr/share/doc/<pkg>/copyright` notices shipped inside the image.

## Clean-Room Provenance Note
SweepRoute is a clean-room implementation inspired by publicly observable
non-custodial stablecoin gateway workflows (deterministic CREATE2 forwarding,
batch sweeping, self-hosted merchant/operator dashboard, and outbound HMAC
webhooks). Zero source code, assets, or proprietary artifacts were copied from
third-party payment gateway implementations.
