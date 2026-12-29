# Library utilization registry — sweeproute-node

- Purpose: library first, compose library calls second, custom code last.
- Custom code is thin domain glue only: domain rules, adapters, payload mapping.
- A missing capability is composed from library calls before hand-rolling.
- Every packet reports capabilities used, glue added, hand-rolled lines
  deleted, and net manual lines. Net manual lines go down, or a dated waiver
  explains why not.
- Utilization percent means used applicable capabilities divided by all
  applicable capabilities. It is `UNKNOWN` until an owner packet audits the
  denominator against the exact library version. Never estimate it.
- An unused dependency is a defect. Duplicate capability across libraries:
  pick one, delete the other.
- A new library row needs exact version, licence, Rust 1.101.0 proof, and a
  feature-off proof (the dependency leaves the tree when the flag is off).
- This file replaces the old lane `report.md`. Do not re-add `report.md`.

## Evidence basis for this revision

- Base: `main` at `5be71c6960a3c0323890a77eb34e90edd06b6a79`.
- Versions are copied from `Cargo.toml` / `Cargo.lock` on that base.
- Capabilities used are copied from call sites in `src/`, `Dockerfile`, and
  `docker/` on that base. File line counts are the whole glue file, tests
  included, measured on that base. They are not "lines added by the packet".
- Hand-rolled lines deleted and utilization percent were not proven by the
  merged packets, so they stay `UNKNOWN`. Licence is `UNKNOWN` here until a
  supply-chain packet records it from crate metadata; do not guess it.
- Corrections against the old lane report: no utilization percent is claimed,
  no Rust-compatibility pass is claimed from this docs change, and the old
  clippy / `time/macros` / test-gating edits are dropped (they were unrelated
  churn, and some are already superseded on current `main`).

## Merged libraries (proven on base)

| Library | Exact version | Feature flag | Capabilities used (proven call sites) | Glue file lines (incl. tests) | Hand-rolled deleted | Utilization % |
|---|---|---|---|---:|---|---|
| casbin | `=3.0.0`, `default-features = false`, `runtime-tokio` | none — always compiled (gap: no `rbac` flag yet) | `DefaultModel::from_str` model text with tenant/project domains, `StringAdapter` policy lines, role grouping lines (`g, subject, role, domain`), `Enforcer::new`, `enforce((subject, domain, resource, action))` in `src/rbac.rs`; cross-tenant and cross-project denial tested there | `src/rbac.rs` 605 | UNKNOWN | UNKNOWN |
| chacha20poly1305 | `0.10` (lock `0.10.1`), optional | `encrypted-file-secrets`, on by default; CI proves it leaves the `--no-default-features` tree | `XChaCha20Poly1305`, `Key::from_slice`, `XNonce` AEAD seal/open of the encrypted secret file in `src/secrets.rs` and the passphrase backup archive in `src/secrets/backup.rs` | `src/secrets.rs` 752 (shared with rows below) | UNKNOWN | UNKNOWN |
| argon2 | `0.5` (lock `0.5.3`) | none — always compiled | `Argon2::default` password hashing/verification in `src/auth.rs`; `Argon2::new(Algorithm::Argon2id, Version::V0x13, Params)` backup-archive KDF in `src/secrets/backup.rs` | shared, see above | UNKNOWN | UNKNOWN |
| secrecy | `0.10` (lock `0.10.3`) | none — always compiled | `SecretString` / `ExposeSecret` for secret values across `src/secrets.rs`, `src/auth.rs`, API and signed-config code | shared, see above | UNKNOWN | UNKNOWN |
| zeroize | `1` (lock `1.9.2`) | none — always compiled | `Zeroizing` buffers in `src/secrets.rs`, `src/age_backup.rs`, `src/main.rs` | shared, see above | UNKNOWN | UNKNOWN |
| subtle | `2` (lock `2.6.1`) | none — always compiled | `ConstantTimeEq` comparisons in `src/secrets.rs` and `src/auth.rs` | shared, see above | UNKNOWN | UNKNOWN |
| sha2 | `0.10` (lock `0.10.9`; a second `0.11.3` is also in the lock via other crates) | none — always compiled | `Sha256` / `Digest` fingerprints in `src/secrets.rs`, `src/auth.rs`, `src/backup.rs`; HMAC-SHA256 key derivation for the secret-file cipher | shared, see above | UNKNOWN | UNKNOWN |
| moka | `0.12.16`, `default-features = false`, `sync`, optional | `cache`, off by default; CI runs `cargo test --features cache cache::tests` | `moka::sync::Cache` builder with `max_capacity`, `time_to_live`, `time_to_idle`; `get`, `insert`, `entry_count`, `invalidate_all` per namespace in `src/cache.rs`. Async cache, weighted capacity, and moka's own metrics are not used (metrics are hand-counted glue) | `src/cache.rs` 302 | UNKNOWN | UNKNOWN |
| age | `=0.11.5`, `default-features = false`, optional | `secret-backup-age`, off by default; CI proves it is absent from the default tree and runs its tests with the flag on | `age::encrypt` / `age::decrypt` with `age::x25519::Recipient` / `x25519::Identity` parsing and generation in `src/age_backup.rs`. Passphrase (scrypt) recipients are not used | `src/age_backup.rs` 361 | UNKNOWN | UNKNOWN |
| tower_governor (governor 0.10.4) | `=0.8.0`, `default-features = false`, `axum`, optional; licence MIT OR Apache-2.0 (crate metadata) | `ratelimit`, off by default; `cargo tree` proves it absent from default and `--no-default-features` trees, present with `--features ratelimit` | `GovernorConfigBuilder::per_second(1).burst_size(60)` (docs.rs 0.8.0: one element replenished per second), `GovernorLayer::new`, default `PeerIpKeyExtractor`, `limiter().retain_recent()` eviction in `src/ratelimit.rs`; attached in `api::build_router`, connect-info serving in `main`; 429-after-burst and per-IP isolation tested. SmartIp/Global extractors, `use_headers`, custom error handler not used. Keyed core `RateLimiter` auth checks retained (per-user, not replaced) | `src/ratelimit.rs` 112 | 0 (none safely replaced; see capabilities) | UNKNOWN |
| alloy-provider | `=1.0.42` (lock `1.0.42`), `default-features = false`, `reqwest` + `reqwest-rustls-tls`, optional | `chains-alloy`, off by default; CI feature matrix proves `--all-features` builds and the minimal tree stays free of it via the optional-dependency gate | `RootProvider::new_http` provider construction (local only, no network call), `Provider::get_chain_id`, `Provider::get_block_number` behind the local `ChainReader` trait in `src/chains_alloy.rs`; config fails closed on empty/invalid/non-http(s) RPC URL and never echoes the URL in errors. No signer, no transaction sending, no primitives/ABI crates (those stay in sweeproute-core) | `src/chains_alloy.rs` 222 | UNKNOWN | UNKNOWN |
| tantivy | `0.25` (lock `0.25.0`), optional | `search`, off by default (not in `default`); CI `--all-features` check compiles it and the minimal/default tree excludes it | `Schema::builder` with `STRING`/`TEXT` fields (`doc_id`, `merchant_domain`, `kind`, `title`, `body`; no secret-like field), `IndexBuilder::create_in_ram`, `IndexWriter` via `Index::writer` + `doc!` + `commit`, `QueryParser::for_index`, `TermQuery` on `merchant_domain` combined as a mandatory `BooleanQuery` clause, `TopDocs` collector and reader/searcher in `src/search.rs`. Every query is scoped to one merchant domain; the in-RAM index is rebuildable from scratch (`MerchantSearch::rebuild` deletes and rebuilds, proven in tests). Facets are not used | `src/search.rs` 337 | UNKNOWN | UNKNOWN |
| rmcp | `=3.17.1` (lock `3.17.1`), optional, `default-features = false`, features `server`, `macros`, `transport-streamable-http-server`; licence Apache-2.0 (crate metadata) | `mcp`, off by default (not in `default`); CI proves `rmcp` is absent from the default `cargo tree` and runs the packet tests with `--features mcp` | `#[tool]` / `#[tool_router]` / `#[tool_handler]` macros and `ToolRouter` for the four read-only tools, `StreamableHttpService::new` with `LocalSessionManager` and `StreamableHttpServerConfig::with_allowed_hosts` mounted on Axum at `/mcp` in `src/api/mcp_route.rs`, `Extension<Parts>` session-claims extraction, `ServerConfig` / `ServerCapabilities::builder().enable_tools()` in `src/mcp_server.rs`. rmcp owns the MCP protocol; node code is tool definitions plus Casbin glue (`crate::rbac` tenant/project domains, deny by default). No secret values, no private keys and no money movement over MCP; a write tool would need an explicit catalogue scope (none is shipped). Client transports, stdio transport and the auth (OAuth) feature are not used | `src/mcp_server.rs` + `src/api/mcp_route.rs` | UNKNOWN | UNKNOWN |
| tini | UNKNOWN (Debian `bookworm-slim` apt package, unpinned) | none — always the container entrypoint | PID 1 in `Dockerfile` (`ENTRYPOINT ["/usr/bin/tini", "--", ...]`): signal forwarding and zombie reaping for `docker/entrypoint.sh`, which handles graceful shutdown. See `docs/CONTAINER-SUPERVISION.md` | `docker/entrypoint.sh` 139, `docker/supervision.sh` 116 | UNKNOWN | UNKNOWN |
| (bridge quote validation) | std checked integer arithmetic only, no new crate | none — always compiled | `src/smart_bridge.rs` behind the default-off `smart-bridge` feature recomputes effective spread from quote amounts with checked `u128` arithmetic and rejects quotes above the operator cap on every path; the earlier lane version added backoff/async-trait/rand/thiserror for an execution layer that is not part of this packet, so no new dependency was taken | `src/smart_bridge.rs` 250 | UNKNOWN | UNKNOWN |
| hmac (fiat) | `0.12` (lock `0.12.1`) | none — always compiled | `Hmac<Sha256>` with `Mac::verify_slice` for fiat provider webhook verification in `src/fiat.rs` behind the default-off `fiat` feature; placeholder secrets fail closed and the secret-as-signature scheme of the earlier lane is rejected by regression test | `src/fiat.rs` 300 | UNKNOWN | UNKNOWN |
| hmac (card-onramp) | `0.12` (lock `0.12.1`) | none — always compiled | `Hmac<Sha256>` with `Mac::verify_slice` for card provider webhook verification in `src/card_onramp.rs` behind the default-off `card-onramp` feature; known placeholder secrets are rejected at config build time (fail-closed) | `src/card_onramp.rs` 380 | UNKNOWN | UNKNOWN |
| garde | `=0.23.0`, `default-features = false`, optional, features `derive`, `email`, `url`, `regex` | `validation` and `onboarding`, both off by default (not in `default`); chosen over `validator` because the foundation plan prefers garde and it resolves for this packet — CI on this PR is the Rust 1.101.0 proof | `Validate` derive on `CreateInvoiceInput` in `src/validation.rs`: `range(min = 1)` on `amount_minor` (zero/negative rejected), `pattern` (regex) EVM-style address rule on `recipient_address`, `email` on `customer_email`, `url` on `webhook_url`, `length(min = 3, max = 3)` on `currency`; garde `Report` mapped to the single `ValidationError` shape. No hand-rolled field validation replaces garde. Also `Validate` derive on `MerchantSignupInput` in `src/onboarding.rs` (feature `onboarding`): `length(min = 2, max = 80)` on `business_name`, `email` on `contact_email`, `length(min = 3, max = 3)` on `settlement_currency`; garde `Report` mapped to `OnboardingError::InvalidInput`. The signup stage machine around it is domain glue, not field validation | `src/validation.rs` 156; `src/onboarding.rs` 227 (155 glue + 72 tests) | UNKNOWN | UNKNOWN |
| hmac | `0.12` (lock `0.12.1`) | none — always compiled | `Hmac<Sha256>` with `Mac::verify_slice` (constant-time) for Shopify webhook and OAuth-callback verification in `src/shopify.rs` behind the default-off `shopify` feature; invalid, malformed or empty-secret signatures fail closed. No hand-rolled HMAC or digest comparison | `src/shopify.rs` 330 | UNKNOWN | UNKNOWN |
| url | `2` (lock `2.5.9`), direct dependency (always compiled since the comms library-replacement packet) | `checkout`, off by default (not in `default`); also enabled by `chains-alloy` and by `checkout-popup` (below). Always compiled because the signed-config sync endpoint validation uses it in every build: `Url::parse` scheme/username/password/host checks in `src/signed_config/sync.rs` (`validate_sync_endpoint`), replacing hand-rolled `split("://")` authority parsing; the whitespace/control/query/fragment/backslash rejections and the loopback allowlist stay as explicit pre-checks because the parser would silently reinterpret some of those | `Url::parse`, `path_segments_mut` (`pop_if_empty`, `push`), `path_segments`, scheme/username/password/query/fragment checks in `src/checkout_link.rs`: the hosted payment link is `base` + `pay/<uuid>`; base must be https with no credentials, query or fragment, and the payment id must not be the nil UUID. QR encode and templates/UI from the planned `checkout` row are not in this packet (QR already lives in the invoice feature; hosted pages are a separate packet) | `src/checkout_link.rs` 247 (155 glue + 92 tests) | UNKNOWN | UNKNOWN |
| url | `2` (lock `2.5.9`), optional (same crate as the row above; no new dependency) | `checkout-popup`, off by default (not in `default`); local proof: `url` is not a direct dependency in the `--no-default-features` tree and is one with `--features checkout-popup` | `Url::parse`, `Url::origin().ascii_serialization()` allowlist matching, `path_segments_mut` (`pop_if_empty`, `push`) with library percent-encoding of the invoice id as one segment, scheme/host/username/password/path/query/fragment checks in `src/checkout_popup.rs`: the embed URL is an allowlisted https origin + `pay/<invoice-id>`, rendered as a single attribute-escaped `iframe` snippet with no script of our own. Bad origins are refused (non-https, credentials, path/query/fragment, not allowlisted, empty allowlist) | `src/checkout_popup.rs` 270 (182 glue + 88 tests) | UNKNOWN | UNKNOWN |
| tracing-appender | `=0.2.6` (lock `0.2.6`), optional | `log-rotation`, off by default (not in `default`); the dependency is optional, so a build without the flag does not compile it | `RollingFileAppender::builder` with `Rotation::DAILY`, `filename_prefix`, `filename_suffix`, built from validated config in `src/log_rotation.rs`; `tracing_appender::non_blocking` writer with its worker guard held inside the module's `LogRotationGuard`; construction fails closed when the directory is refused (tested with a regular file as the directory in `src/log_rotation/tests.rs`). No hand-rolled rotation code; existing stdout logging in `src/main.rs` is unchanged when the feature is off | `src/log_rotation.rs` 243 (139 glue + 104 tests) | UNKNOWN | UNKNOWN |
| axum ws (tokio-tungstenite via axum) | axum `0.8` (lock `0.8.9`), `ws` feature pulls `tokio-tungstenite 0.29.0` / `tungstenite 0.29.0` (lock) — no direct tokio-tungstenite dependency | `websocket`, off by default (not in `default`); the dependency leaves the default tree because it is only enabled by this flag | `WebSocketUpgrade::on_upgrade`, `WebSocket` send/recv and protocol ping handling in `src/api/websocket.rs`; fan-out is `tokio::sync::broadcast` (bounded channel, lagged subscribers reported, not blocked) from the already-present `tokio` dependency; `WsEvent::Ping` is answered with `WsEvent::Heartbeat`; route `/api/events/ws` mounts in `build_router` only under the flag and runs the existing `require_auth` check before upgrade | `src/api/websocket.rs` 253 | UNKNOWN | UNKNOWN |

| printpdf | `=0.14.0` (lock `0.14.0`), optional, `default-features = false`; licence MIT AND BSD-3-Clause (crate metadata). Default features off is load-bearing: the default `html` feature pulls azul-layout → hyphenation → bincode 1.3.3 (unmaintained, RUSTSEC-2025-0141), which fails the audit gate; the core ops API used here needs no default feature | `export`, off by default (not in `default`); the dependency is optional, so a build without the flag does not compile it | `PdfDocument::new`, `PdfPage::new(Mm(210.0), Mm(297.0), ops)`, `Op::StartTextSection`/`SetTextCursor`/`SetFont` with `PdfFontHandle::Builtin(BuiltinFont::Helvetica)`/`ShowText`/`AddLineBreak`/`EndTextSection`, `save(&PdfSaveOptions::default(), ..)` to in-memory bytes in `src/export.rs`. No hand-rolled PDF code. CSV read import and multi-page layout are not used | `src/export.rs` 185 (132 glue + 53 tests, shared with the csv row) | UNKNOWN | UNKNOWN |
| csv | `=1.4.0` (lock `1.4.0`), optional; licence MIT OR Unlicense (crate metadata) | `export`, off by default (not in `default`) | `csv::Writer::from_writer(Vec::new())`, `serialize` of the serde `InvoiceExportRow`, `into_inner` flush in `src/export.rs`; quoting/escaping is the library's. CSV reading is not used yet | shared, see above | UNKNOWN | UNKNOWN |

## Dev-only test infrastructure (never in the shipped binary)

| Library | Exact version | Where it is used | Glue file lines |
|---|---|---|---:|
| wiremock | `=0.6.5` (dev-dependency; licence MIT OR Apache-2.0, crate metadata) | `MockServer::start`, `Mock::given` with `method`/`path` matchers, `ResponseTemplate`, `expect(1)` + `verify()` in `tests/test_infra.rs`: a canned `/health` reply is served and counted, and an unmatched path gets the library 404. No hand-rolled stub server | `tests/test_infra.rs` 70 (shared with the testcontainers row) |
| testcontainers | `=0.29.2` (dev-dependency; licence MIT OR Apache-2.0, crate metadata) | `GenericImage::new("postgres", "16-alpine")` with `WaitFor::message_on_stderr`, `with_env_var`, `AsyncRunner::start`, `get_host_port_ipv4` in `tests/test_infra.rs`. The container test is `#[ignore]`d because it needs a Docker daemon; it runs on demand, not in CI | shared, see above |
| proptest | `=1.12.0` (dev-dependency; licence MIT OR Apache-2.0, crate metadata) | `proptest!` property in `tests/test_infra_smoke.rs` on the shared core's public `sweeproute_core::fees::quote_split`/`SplitRequest`: for sweepable quotes, merchant net + operator fee + platform fee = gross amount. Dev only: `cargo tree -e normal` contains no proptest (proof in the packet PR body) | `tests/test_infra_smoke.rs` (shared with the insta row) |
| insta | `=1.49.0` (dev-dependency; licence Apache-2.0, crate metadata) | `insta::assert_snapshot!` (inline snapshot) in `tests/test_infra_smoke.rs` pinning the fee-breakdown display string. Dev only: `cargo tree -e normal` contains no insta (proof in the packet PR body) | shared, see above |
| wiremock (RPC round-trip) | `=0.6.5` (dev-dependency, see row above) | Second wiremock proof in `tests/test_infra_smoke.rs`: `Mock::given(method("POST")).and(path("/rpc")).and(body_json(..))` with `ResponseTemplate::new(200).set_body_json(..)`, round-tripped over localhost HTTP with the node's existing `reqwest` client | shared, see above |

## Protocol boundaries (no new library)

| Boundary | Feature flag | What is proven | Glue file lines (incl. tests) |
|---|---|---|---:|
| checkout-hosted page | `checkout-hosted`, off by default (not in `default`) | Self-contained hosted payment page in `src/checkout_hosted.rs`, using no new library and no existing optional dependency (`std` string building only): typed invoice inputs (amount in minor units, token symbol, payment address, expiry as Unix seconds) are validated fail-closed — an invoice expired at the caller-supplied `now_unix` is refused, as are empty/control-carrying fields and decimals above 18 — and every interpolated text value is HTML-escaped (`&`, `<`, `>`, `"`, `'`). The page contains no JavaScript, no external assets and no secret. Amount display is decimal-point placement only; money rules stay in `sweeproute-core`. Licence, Rust 1.101.0 per-library proof and utilization for any library: UNKNOWN (no library is used) | `src/checkout_hosted.rs` 269 (181 glue + 88 tests) |
| x402 wire boundary | `x402`, off by default (not in `default`) | `PaymentRequiredChallenge` (402 body: `x402Version`, `accepts[]` with scheme/network/asset/payTo/maxAmountRequired/resource/maxTimeoutSeconds) and `PaymentPayload` header decode/encode in `src/x402.rs`, using only `serde`/`serde_json`/`base64`, which the tree already always compiles. Fail-closed validation: only version 1 and scheme `exact`, positive decimal amounts, EVM text-shape addresses, non-empty fields, payment window opens before it closes. No route, no settlement, no signature verification, no money logic (that stays in `sweeproute-core`) | `src/x402.rs` 423 (312 glue + 111 tests) |
| onboarding referral + top-up intent | `onboarding-referral`, off by default (not in `default`); no new dependency, so the feature-off tree is unchanged by construction (CI `--all-features` / minimal checks are the proof on this packet) | `ReferralCode::generate` / `parse` and `TopUpIntent::new` in `src/onboarding_referral.rs`, using `sha2` (`Sha256` / `Digest`, already always compiled) for the referral payload derivation and checksum, and `uuid` merchant ids (already always compiled). Codes are typed and checksummed (`SR-<8 payload chars>-<checksum>`); a bad checksum or shape is refused. A top-up intent is a record type with maker fields (`made_by`, `maker_role`) only: zero/negative amounts, a non-3-uppercase-letter currency, a nil merchant and empty maker fields are refused. No DB, no provider call, no money movement. Utilization % and hand-rolled deleted: UNKNOWN | UNKNOWN |
| checkout partial / overpayment policy | `checkout-partial`, off by default (not in `default`); no new dependency, so the feature-off tree is unchanged by construction (CI `--all-features` / minimal checks are the proof on this packet) | `classify_payment` in `src/checkout_partial.rs`: one payment compared with an invoice gross in integer minor units only (`i64`, checked subtraction, no floats), classified exact / underpaid (shortfall) / overpaid (excess) / expired-payment. Zero or negative payments and a non-positive gross are refused. No DB, no route, no money movement; fee/split money logic stays in `sweeproute-core` and is not reimplemented. Utilization % and hand-rolled deleted: UNKNOWN | UNKNOWN |

## Known gaps in the rows above

- casbin, argon2, secrecy, zeroize, subtle, and sha2 have no feature flag, so
  no feature-off proof exists for them yet.
- casbin builds a fresh enforcer per authorization (documented in
  `src/rbac.rs`); a shared enforcer and a persistent policy adapter are unused
  applicable capabilities, with no dated plan yet.
- moka async cache and weighted capacity are unused; plan or waiver: UNKNOWN.
- age passphrase recipients are unused; plan or waiver: UNKNOWN.
- tini version is unpinned in the image; pinning or recording the shipped
  version is an open supply-chain item.
- Licence and Rust 1.101.0 proof per library: UNKNOWN in this registry. CI on
  `main` is the build proof for the workspace as a whole, not a per-library
  audit, so this file does not claim more than that.

## Planned libraries (not merged; every field UNKNOWN until owner packet)

Seeded from the foundation registry. Presence in this list is a plan, not a
claim that the library is in the tree.

| Library | Planned flag | Applicable capabilities (denominator to audit) | Owner packet |
|---|---|---|---|
| rmcp | `mcp` | server, Streamable HTTP transport, tools, resources, prompts, schemars schemas | foundation-node-mcp-rmcp |
| tower-sessions + axum-login | `sessions` | session store, cookie, expiry, login/logout, auth backend, permissions | foundation-node-sessions |
| apalis | `jobs` | Postgres storage, workers, retry/backoff, cron, outbox jobs | foundation-node-apalis-outbox |
| figment + opentelemetry + metrics + tracing | `config-observability` | layered config, profiles, traces, metrics, logs | foundation-node-config-observability |
| vaultrs / OpenBao client | `secret-openbao` | KV read/write, lease, token auth, health | foundation-node-secret-openbao |
| instant-acme + rustls | `tls-acme` | ACME order/challenge/renewal, TLS config | foundation-node-tls-acme-rustls |
| axum ws / tokio-tungstenite | `realtime` | upgrade, channels, ping/pong, backpressure | foundation-node-realtime-websocket |
| printpdf + csv | `export` | PDF layout/text, CSV write/escape, CSV read import | foundation-node-invoice-pdf-csv (merged: PDF write and CSV write/escape — see the merged rows; CSV read import still planned) |
| fluent | `i18n` | bundles, fallback, plural/selectors, RTL strings | foundation-node-i18n-fluent |
| utoipa + schemars (garde chosen for validation — see merged row above) | `validation-openapi` | OpenAPI derive, JSON schema | foundation-node-validation-openapi |
| wiremock + testcontainers + proptest + insta | dev only | mock HTTP, containers, property tests, snapshots | foundation-node-test-infra (merged: wiremock + testcontainers in `tests/test_infra.rs`; proptest + insta + wiremock RPC round-trip in `tests/test_infra_smoke.rs` — see the dev-only table above) |
| cargo-deny/audit/vet + cosign + Syft + Trivy-or-Grype | CI only | licence/advisory/vet gates, signing, SBOM, image scan | foundation-node-supply-chain (partially merged: cargo-deny + cargo-audit run in CI and `docs/SUPPLY-CHAIN.md` + `scripts/supply-chain-check.sh` record/run them locally; cargo-deny now also denies yanked crates (`yanked = "deny"` in `deny.toml`); cargo-vet has a bootstrap store at `config/supply-chain/` (exemptions only, no certified audits, no CI job yet); Cosign signing, Syft SBOM, and Trivy/Grype image scan are NOT BUILT — see `docs/SUPPLY-CHAIN.md`) |
| qrcode + url + uuid + askama/leptos | `checkout` | QR encode, URL parse, IDs, templates/UI | foundation-node-checkout-links (partially merged: url + uuid hosted payment link only — see the merged `url` row; QR encode already lives in the invoice feature; askama/leptos templates/UI still planned) |
| lettre | `email` | SMTP, templates, OTP mail, notifications | foundation-node-analytics-email-fx |
| rust_decimal + backoff + reqwest | `fx` | decimal money display, retry, provider HTTP | foundation-node-mvp2-fiat |
| statig | `state` | state machines: collect/refund/payout/reserve/chargeback | foundation-node-mvp2-fiat |
| cargo-dist + clap | `installer` | release packaging, CLI, installer, runbook | foundation-node-installer-runbook |

## Weekly update rule

- One owner packet per week refreshes this file from the then-current `main`:
  versions, call sites, glue file lines, feature-off proofs.
- A row moves from planned to merged only with call-site evidence in the tree.
- Utilization percent, deleted-line counts, and licences are filled only from
  measured evidence, never estimated. `UNKNOWN` is a valid, honest value.

## Chain audit decisions — Train C (2026-12-28)

Audited at `main` `04a452b93b3f5c8473670d1a2b8613e280da1ea0`. All four packets
were closed as audit evidence, not merged. Every packet was `CONFLICTING`
against current `main`, reported no CI checks, re-added the banned lane
`report.md`, and carried large unrelated toolchain/edition churn across
`src/api`, `src/db`, `src/secrets`, and signed-config files. No fake-success
code was merged.

| Packet | Decision | Library decision and exact reason |
|---|---|---|
| PR #212 `sr-gha-chains-evm-23` (EVM) | Closed, not merged | EVM stays on the already-merged boundary: `alloy-provider =1.0.42`, feature `chains-alloy` (off by default), `src/chains_alloy.rs` (`RootProvider::new_http`, `get_chain_id`, `get_block_number`, fail-closed RPC URL validation, no signer, no transaction sending). PR #212 added a second, older Alloy stack (`0.8.3`, incl. signer/consensus/network crates) in `crates/sweeproute-modules`, duplicating that capability. Its own head did fix the original defects — `process_payment` returns `PaymentError::PaymentNotImplemented`, no invented/random transaction hash, no always-true two-RPC agreement, and chain clients call a real Alloy provider for `get_chain_id` — so that evidence is recorded here instead of merging the duplicate stack. Any future EVM sending work must extend `chains_alloy`, not revive this packet. |
| PR #210 `sr-gha-bitcoin-audit-27` (Bitcoin) | Closed, not merged | No Bitcoin feature on `main`, and none added. Evidence in the packet: `bdk_wallet 3.2.1` / `bdk_esplora 0.22.3` / `esplora-client 0.12.3` hit an unresolvable dependency conflict (rusqlite/libsqlite3-sys via BDK versus the node's sqlx tree) and BDK API incompatibility on Rust 1.101.0; Litecoin has no maintained BDK/library support found. Decision: Bitcoin/Litecoin stay absent (stronger than default-off) until a maintained BDK release resolves cleanly against the node's tree; never hand-roll wallet, Esplora, or chain code. |
| PR #227 `sr-gha-tron-audit-27` (Tron) | Closed, not merged | No Tron feature on `main`, and none added. The packet hand-rolled Tron address conversion and TRC20 watcher parsing on only `base58 0.2` + `sha2` — no maintained Tron library — and weakened `unsafe_code` from `forbid` to `deny`. Decision: Tron stays parked; a future packet must use a maintained Tron library behind a default-off feature and must not weaken the unsafe lint or hand-roll address/checksum/watcher logic. |
| PR #225 `sr-gha-solana-audit-27` (Solana) | Closed, not merged | No Solana feature on `main`, and none added. The packet is a stub only: its processor returns an error (no fake success — recorded as good evidence), its Solana dependencies are commented out, and it documents the blocker: `solana-sdk/client 1.14` via `curve25519-dalek 3.2.1` requires `zeroize <1.4`, conflicting with `zeroize ^1.5` required elsewhere; a beta upgrade introduced further conflicts. Decision: Solana stays absent until a Solana client version resolves against the node's `zeroize`/core tree; do not merge stub modules that register routes/modules with no library behind them. |

- Rule restated from these audits: no invented transaction hashes, no mock
  or stub payment success, no always-true multi-RPC agreement, and no chain
  module without a real, maintained library behind a default-off feature.
