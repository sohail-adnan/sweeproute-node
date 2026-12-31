// API types for the cloud area. Split out of lib/api/types.ts
// (packet REG-SPLIT): pages and hooks import every type from the
// lib/api/types barrel, never from this file directly.

export interface CloudStatusResponse {
  healthy?: boolean;
  mode?: string;
  activeEndpoint?: string | null;
  endpoints?: string[];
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
// is the shadow control plane's GET /admin/credential-health
// (sweeproute-cloud, shadow/worker/src/services.rs list_secret_health,
// gateway rule: Caller::Admin) — the same route the cloud login
// proves the admin token against. It serves the latest secret-health
// report per operator and secret name: a name, a health state, an
// optional expiry and the last report time. The wire rows also carry
// a SHA-256 fingerprint of the secret; that field is deliberately
// NOT declared here and never rendered — this screen shows names
// and rotation state only, and a value or anything derived from one
// has no place on it. There is no rotation-time field on the wire;
// the page says so instead of inventing one.

/** The health states the shadow core's SecretHealthStatus serves. */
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
