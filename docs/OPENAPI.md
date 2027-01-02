# OpenAPI boundary (N-O1)

The node's APIs are exposed through the utoipa axum integration
(utoipa 6.0.0 + utoipa-axum 0.3.0, exact-pinned in `Cargo.toml`;
schemars 1.2.3 for DTO JSON schemas; garde 0.23.0 for boundary
validation — garde was already the node's chosen validator over
`validator`, see `docs/LIBRARY-UTILIZATION.md`). Routes registered
through `utoipa_axum::routes!` produce both the axum route and
its OpenAPI document entry from one source, so the two cannot
drift apart for converted families.

## Live document

- Path: `GET /api/v1/openapi.json` on the running node (public,
  read-only; the document contains no secret values — see the
  canary test in `src/api/openapi.rs`).
- API version: `1.0.0` (`info.version` in the document), carried
  in the versioned served paths under `/api/v1/`.
- Security schemes declared as the routes actually apply them:
  `api_key` (header `x-api-key`) for the merchant API and
  `session_bearer` (HTTP bearer session token) for session
  routes. Public routes declare no security.
- There is no feature flag: a served node always carries the
  live document (Sohail's 2027-01-02 amendment supersedes the
  December design's default-off `validation-openapi` flag).

## Boundary validation (converted family)

Converted POST routes validate their request DTO with garde
before any handler work. A failure returns HTTP 422 with the
December design's stable shape, one entry per failed field:

```json
{ "errors": [{ "field": "baseAmount", "code": "invalid_amount", "message": "invalid baseAmount" }] }
```

Field names are the wire (camelCase) names; messages name the
rule and never echo the rejected value. All other error
responses keep the node's existing `{ "error": "..." }` shape
and status codes.

## Coverage (Stage 1)

Route total is the route-coverage gate's number
(`scripts/route_coverage.py`, which since this stage also
extracts `utoipa::path`-registered routes):

- Total routes after this stage: **239** — the 238 pre-existing
  routes plus the new document route itself.
- Documented-and-served through the library: **5 of the 238
  pre-existing routes** (plus the document route serving them).
- Converted family: merchant invoice/checkout —
  `POST /api/v1/invoices` (API key), `POST /api/payments`,
  `GET /api/payments` (session), `GET /api/checkout/{id}`,
  `GET /api/checkout/{id}/qr.svg` (public). This family was
  chosen first because it is the merchant-facing API surface,
  its DTOs already carried garde validation, and
  `/api/v1/invoices` already carried the `/api/v1/` version
  prefix, so conversion changed no served path.

## Anti-drift gate

`scripts/check_openapi_drift.py` (CI step `ci_openapi_drift`)
fails when, for the converted surface:

1. a converted route's `utoipa::path` annotation is missing or
   changed, or an annotation appears outside the converted set
   without extending the gate in the same change;
2. a route's declared security scheme differs from the auth its
   handler body actually applies (header read / `require_auth`
   call / neither);
3. a converted request DTO loses any of its three wirings
   (`schemars::JsonSchema`, `utoipa::ToSchema`, `garde::Validate`)
   — field-level schema agreement and the no-echo validation
   shape are additionally proven by the Rust tests in
   `src/api/openapi.rs`, including the secret-field canary;
4. the live document mount, the `/api/v1/openapi.json` path,
   the `1.0.0` version constant, or the exact utoipa pins
   disappear, or the superseded default-off flag returns.

## Stage plan for the remaining 232 pre-existing routes

(239 total minus the 5 converted routes, the document route
itself — which serves the document and is not part of the
documented API — and the SPA fallback.)

Counts are route-coverage map entries by path family.

| Stage | Family | Routes |
| --- | --- | --- |
| 2 | Projects and merchant management (`/api/projects/*`, `/api/merchants`) | 44 |
| 3 | Identity and admin (`/api/auth/*`, `/api/users`, `/api/rbac/*`, `/api/settings`, `/api/secrets/*`) | 30 |
| 4 | Fiat rails (`/api/fiat/*`, split by rail subfamily inside the stage) | 85 |
| 5 | Money-movement operations (`/api/payouts/*`, `/api/sweeps/*`, `/api/wallet-registry/*`, `/api/platform-collector/*`, `/api/escrow`) | 23 |
| 6 | Provider gateways and checkout remainder (`/api/checkout/unified/*`, `/api/whop/*`, `/api/shopify/*` + `/shopify/status`, `/api/card-onramp/*`, `/api/onramp/*`, `/api/offramp` project routes, `/api/smart-bridge/*`) | 26 |
| 7 | Operational remainder (`/health`, `/metrics`, `/mcp`, `/api/search`, `/api/analytics`, `/api/alerts`, `/api/backup/*`, `/api/blacklist/*`, `/api/cloud/*`, `/api/email/*`, `/api/events`, `/api/overview`, `/api/remote-patches/*`, `/api/watcher/*`, `/api/webhooks/*`) | 24 |

The SPA fallback (`/*spa`) is not an API route and stays outside
the document by design. Each stage converts its family the same
way Stage 1 did: `routes!` registration only, DTO schemas,
garde boundary validation with the stable 422 shape, declared
security matching applied security, and the drift gate's
converted set extended in the same pull request.
