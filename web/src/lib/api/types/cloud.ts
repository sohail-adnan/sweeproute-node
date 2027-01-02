// API types for the cloud area. Split out of lib/api/types.ts
// (packet REG-SPLIT): pages and hooks import every type from the
// lib/api/types barrel, never from this file directly.

export interface CloudStatusResponse {
  healthy?: boolean;
  mode?: string;
  activeEndpoint?: string | null;
  endpoints?: string[];
}

// Story C1 — the deployed cloud Worker's operator list and create
// routes (sweeproute-cloud, adapters/cloudflare-worker/src/admin.rs).
export interface OperatorRecord {
  id: string;
  name: string;
  operatorCollector: string;
  status: string;
  policyEpoch: number;
  createdAt: string;
}

/** GET /admin/operators?limit=…&cursor=… */
export interface OperatorListResponse {
  operators: OperatorRecord[];
  nextCursor: string | null;
}

/** POST /admin/operators */
export interface CreateOperatorRequest {
  name: string;
  operatorCollector: string;
}

// Story C3 — the deployed cloud Worker's operator-control routes
// (sweeproute-cloud, adapters/cloudflare-worker/src/admin_control.rs,
// ported by MCP-C2 / cloud PR 218). Every shape below is copied from
// that file's handlers; a route with no handler there is never
// described here.

/** The thirteen region switches, by their wire names in
 *  sweeproute-core's RailRegion registry (signedconfig/regions.rs).
 *  Only a decided region appears in a read answer; a region absent
 *  from the answer is undecided, which is its own honest state. */
export const REGION_SWITCH_REGIONS = [
  'upi',
  'sepa',
  'khqr',
  'europe',
  'spei',
  'egypt',
  'gulf',
  'promptpay',
  'vietqr',
  'paynow',
  'duitnow',
  'qrph',
  'qris',
] as const;

export type RegionSwitchRegion = (typeof REGION_SWITCH_REGIONS)[number];

export interface RegionSwitchEntry {
  region: string;
  enabled: boolean;
}

/** GET /admin/region-switches?operatorId=… */
export interface RegionSwitchesResponse {
  operatorId: string;
  switches: RegionSwitchEntry[];
  effectiveOn: string;
}

/** PUT /admin/region-switches — set one region's decision. */
export interface SetRegionSwitchRequest {
  operatorId: string;
  region: string;
  enabled: boolean;
}

export interface SetRegionSwitchResponse {
  status: string;
  operatorId: string;
  region: string;
  enabled: boolean;
  effectiveOn: string;
}

/** DELETE /admin/region-switches — clear one region's decision, so
 *  the region returns to undecided. The Worker reads the body. */
export interface ClearRegionSwitchRequest {
  operatorId: string;
  region: string;
}

export interface ClearRegionSwitchResponse {
  status: string;
  operatorId: string;
  region: string;
  effectiveOn: string;
}

// The signed-config publish document: the WireConfig JSON form from
// sweeproute-core (signedconfig/wire.rs, camelCase, unknown fields
// refused by the Worker). The screen sends the document exactly as
// the signing tool produced it; it never builds or signs one.
export interface WireFeeTerms {
  flatMicros: number;
  platformBps: number;
}

export interface WireVolumeTier {
  minWeeklyVolumeUsdMicros: number;
  terms: WireFeeTerms;
}

export interface WireMerchantOverride {
  merchantId: string;
  terms: WireFeeTerms;
}

export interface WireFeePolicy {
  defaultTerms: WireFeeTerms;
  tiers: WireVolumeTier[];
  operatorOverride?: WireFeeTerms | null;
  merchantOverrides?: WireMerchantOverride[];
  operatorMarkupBps: number;
  operatorBpsCap: number;
}

export interface WireRegionSwitch {
  region: string;
  enabled: boolean;
}

export interface SignedConfigPublishRequest {
  keyId: string;
  operatorId: string;
  epoch: number;
  issuedAt: number;
  expiresAt: number;
  graceSecs: number;
  revokedAt: number;
  revocationMode: string;
  revocationGraceDays: number;
  revocationReasonCode: number;
  revocationEffectiveAt: number;
  revocationRequestedBy: string;
  revocationSecondApprover: string;
  feePolicy: WireFeePolicy;
  flags: number;
  regionSwitches?: WireRegionSwitch[];
  signatureHex: string;
}

/** POST /admin/signed-config — 201 on publish; a region-switch
 *  mismatch or a non-increasing epoch is refused with 409. */
export interface SignedConfigPublishResponse {
  status: string;
  operatorId: string;
  epoch: number;
}

// Story C6 — secret status. The cloud's one secret-status surface
// is the deployed cloud Worker's GET /admin/credential-health
// (sweeproute-cloud, adapters/cloudflare-worker/src/admin.rs,
// ported by cloud PR 224 from the retired shadow control plane;
// the node reports into it through the PR 225 ingest,
// POST /operator/credential-health) — the same route the cloud
// login proves the admin token against. It serves the latest secret-health
// report per operator and secret name: a name, a health state, an
// optional expiry and the last report time. The wire rows also carry
// a SHA-256 fingerprint of the secret; that field is deliberately
// NOT declared here and never rendered — this screen shows names
// and rotation state only, and a value or anything derived from one
// has no place on it. There is no rotation-time field on the wire;
// the page says so instead of inventing one.

/** The health states the deployed Worker's credential-health wire serves. */
export type CredentialHealthStatus = 'ok' | 'expiring' | 'expired' | 'missing';

export interface CredentialHealthEntry {
  operatorId: string;
  operatorName: string;
  name: string;
  status: CredentialHealthStatus;
  expiresAt: number | null;
  reportedAt: number;
}

/** GET /admin/credential-health */
export interface CredentialHealthResponse {
  credentialHealth: CredentialHealthEntry[];
}

// Story C2 — scoped keys. The deployed cloud Worker's operator-key
// routes (sweeproute-cloud, adapters/cloudflare-worker/src/
// admin_control.rs, ported by MCP-C2; Casbin policy rows for
// admin-legacy on /admin/operators/keys GET/POST/DELETE in
// crates/policy). Every shape below is copied from that file's
// handlers and from d1_store.rs's KeyListItem (camelCase on the
// wire); a route with no handler there is never described here.

/** The scopes a scoped operator key can carry: sweeproute-core's
 *  policy Scope vocabulary, kebab-case on the wire
 *  (crates/policy/src/lib.rs, serde rename_all = "kebab-case"). */
export const OPERATOR_KEY_SCOPES = ['config-read', 'heartbeat-write', 'catchup-write'] as const;

export type OperatorKeyScope = (typeof OPERATOR_KEY_SCOPES)[number];

/** One row of GET /admin/operators/keys: key metadata only. The
 *  Worker stores a SHA-256 hash of each key and serves no hash, no
 *  secret and no fingerprint here — the list can never show key
 *  material. `revoked` is the stored 0/1 flag. */
export interface OperatorKeyEntry {
  id: string;
  operatorId: string;
  operatorName: string;
  scopes: OperatorKeyScope[];
  revoked: number;
}

/** GET /admin/operators/keys */
export interface OperatorKeysResponse {
  keys: OperatorKeyEntry[];
}

/** POST /admin/operators/keys — issue a scoped key. The Worker
 *  refuses an empty keyId or operatorId, an empty scope list, an
 *  unknown operator and a key id that already exists. */
export interface IssueOperatorKeyRequest {
  keyId: string;
  operatorId: string;
  scopes: OperatorKeyScope[];
}

/** The issue answer (201): the key's identity plus the secret
 *  material itself, served exactly once — the Worker keeps only
 *  the hash, so no later read can return it. */
export interface IssueOperatorKeyResponse {
  keyId: string;
  operatorId: string;
  scopes: OperatorKeyScope[];
  secretHex: string;
}

/** DELETE /admin/operators/keys — revoke one key by id. The Worker
 *  reads the body. */
export interface RevokeOperatorKeyRequest {
  keyId: string;
}

export interface RevokeOperatorKeyResponse {
  status: string;
  keyId: string;
}

// Story C4 — deployed factory registrations and fee policies from the
// cloud Worker (admin.rs and lib.rs). Values are kept in the wire units
// and returned form; the console does not normalize addresses or fees.
export interface FactoryDeploymentRecord {
  chainId: number;
  factoryAddress: string;
  initCodeHash: string;
  feePolicySigner: string;
  platformCollector: string;
  deployedAt: string | null;
}

export interface DeploymentsResponse {
  deployments: FactoryDeploymentRecord[];
}

export interface UpsertDeploymentRequest {
  chainId: number;
  factoryAddress: string;
  initCodeHash: string;
  feePolicySigner: string;
  platformCollector: string;
}

export interface UpsertDeploymentResponse {
  status: string;
  deployment: FactoryDeploymentRecord;
}

export type FeePolicy = {
  chainId: number;
  operatorCollector: string;
  recipient: string;
  flatFeeUsdMicros: number;
  platformFeeBps: number;
  operatorFeeBps: number;
  epoch: number;
};

export interface FeePolicyResponse {
  policy: FeePolicy;
}

export interface UpsertFeePolicyRequest {
  policy: FeePolicy;
  previousDaySettledVolumeUsdMicros: number | null;
  reason: string;
}

export interface UpsertFeePolicyResponse {
  status: string;
  policy: FeePolicy;
}

/** POST /admin/licence/revoke — the only licence route the Worker
 *  exposes; there is no licence read route (see the licence page). */
export interface RevokeLicenceRequest {
  operatorId: string;
  revokedAt: number;
  revocationMode: 'immediate' | 'grace';
  revocationGraceDays: number;
  confirm?: boolean;
}

export interface RevokeLicenceResponse {
  status: string;
  operatorId: string;
  revocationMode: string;
  revocationGraceDays: number;
  revocationEffectiveAt: number;
  epoch: number;
  scope: string;
}

// Story C5 — audit log. The deployed cloud Worker's
// GET /admin/audit-log (sweeproute-cloud,
// adapters/cloudflare-worker/src/admin.rs list_audit_log, authorised
// by the distinct admin token) serves the fee-policy audit log,
// newest first, cursor-paged: `limit` is clamped by the Worker
// (default 100, maximum 500) and `cursor` is the last id of the
// previous page, answered back as `nextCursor` (null on the last
// page). The route supports no other filter and no detail route:
// every field below is on the list row itself. Old values are null
// for the first recorded change of a policy.
export interface AuditLogEntry {
  id: number;
  chainId: number;
  operatorCollector: string;
  recipient: string;
  oldFlatUsdMicros: number | null;
  newFlatUsdMicros: number;
  oldPlatformBps: number | null;
  newPlatformBps: number;
  oldOperatorBps: number | null;
  newOperatorBps: number;
  actor: string;
  reason: string | null;
  createdAt: string;
}

/** GET /admin/audit-log?limit=…&cursor=… */
export interface AuditLogResponse {
  auditLogs: AuditLogEntry[];
  nextCursor: string | null;
}

// Story C5 search — the U3 cloud search port's shape. The shadow
// search design (sweeproute-cloud, shadow/src/search.rs) serves
// GET /admin/search?q=… from the shadow Worker: the query becomes
// one quoted FTS5 phrase over the audit detail text (128 characters
// at most; an empty or overlong query is a 400), and each hit is the
// typed AuditSearchHit below, answered as { results: [...] }, at
// most 50 hits, newest first. That route is NOT yet in the deployed
// Worker surface (adapters/cloudflare-worker registers no
// /admin/search today), so a search can honestly fail with the
// Worker's own refusal — the screen surfaces that error and never
// substitutes client-side filtering for the search path.
export interface AuditSearchHit {
  seq: number;
  actor: string;
  action: string;
  detail: string;
}

/** GET /admin/search?q=… (shadow search port shape, story U3) */
export interface AuditSearchResponse {
  results: AuditSearchHit[];
}

// C-AUTH Part 4 — managed admin identities. The deployed cloud
// Worker's identity routes (sweeproute-cloud,
// adapters/cloudflare-worker/src/admin_control.rs, migration
// 0016): admin identities live in the service (D1), not in a
// hand-edited JSON secret. Every shape below is copied from that
// file's handlers and from d1_store.rs's AdminIdentityListItem
// (camelCase on the wire); a route with no handler there is never
// described here.

/** One row of GET /admin/identities: identity metadata only. The
 *  Worker stores only a SHA-256 hash of each identity's token and
 *  serves no hash and no token on the read — the list can never
 *  show credential material. Times are unix seconds; `expiresAt`
 *  is null for an identity with no expiry and `revokedAt` is null
 *  while the identity is active. */
export interface AdminIdentityEntry {
  id: string;
  createdBy: string;
  createdAt: number;
  expiresAt: number | null;
  revokedAt: number | null;
}

/** GET /admin/identities */
export interface AdminIdentitiesResponse {
  identities: AdminIdentityEntry[];
}

/** POST /admin/identities — issue a managed identity. The Worker
 *  refuses an invalid or reserved identity id, a duplicate id,
 *  and an expiry at or before now. */
export interface IssueAdminIdentityRequest {
  id: string;
  expiresAt?: number | null;
}

/** The issue answer (201): the identity plus its token, served
 *  exactly once — the Worker keeps only the hash, so no later
 *  read can return it. */
export interface IssueAdminIdentityResponse {
  id: string;
  token: string;
  expiresAt: number | null;
}

/** POST /admin/identities/rotate — replace one identity's token.
 *  The old token stops working the moment the rotation commits. */
export interface RotateAdminIdentityRequest {
  id: string;
}

/** The rotation answer: the identity plus its NEW token, served
 *  exactly once, under the same shown-once rule as issuance. */
export interface RotateAdminIdentityResponse {
  id: string;
  token: string;
}

/** DELETE /admin/identities — revoke one identity by id. The
 *  Worker reads the body. Revocation is terminal. */
export interface RevokeAdminIdentityRequest {
  id: string;
}

export interface RevokeAdminIdentityResponse {
  status: string;
  id: string;
}
