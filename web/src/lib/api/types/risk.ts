// API types for the risk and operations area (story N8). Split
// out of lib/api/types.ts (packet REG-SPLIT): pages and hooks
// import every type from the lib/api/types barrel, never from
// this file directly. Every shape below mirrors the JSON its
// handler in src/api/ serves — field for field, nullability
// included — so a screen renders a served value exactly as the
// node sent it and never has to invent one.

// ── Blacklist monitor (src/api/blacklist.rs) ────────────────

/** One stored blacklist state row: the monitor's last word on
 * one address on one chain, exactly as list_blacklist_states
 * serves it. */
export interface BlacklistState {
  chainId: number;
  tokenAddress: string;
  address: string;
  targetKind: string;
  tenantId: string | null;
  projectId: string | null;
  blacklisted: boolean;
  firstDetectedBlock: number | null;
  firstDetectedTx: string | null;
  lastCheckedBlock: number | null;
}

/** One active new-invoice pause, exactly as
 * list_blacklist_pauses serves it. */
export interface BlacklistPause {
  chainId: number;
  scopeKind: string;
  scopeId: string;
  source: string;
  reason: string | null;
}

export interface BlacklistStatusResponse {
  states: BlacklistState[];
  pauses: BlacklistPause[];
}

/** The pause and resume body: the chain, the scope kind
 * (platform, tenant or project), the scope id the scope kind
 * needs, and an optional operator reason. */
export interface BlacklistActionRequest {
  chainId: number;
  scopeKind: string;
  scopeId?: string;
  reason?: string;
}

export interface BlacklistActionResponse {
  chainId: number;
  scopeKind: string;
  scopeId: string;
  paused: boolean;
  lifted?: number;
}

// ── Analytics funnel (src/api/health_routes.rs, src/analytics.rs) ──

export interface ConversionFunnel {
  totalCreated: number;
  totalPaid: number;
  totalSwept: number;
  createdToPaidRate: number;
  paidToSweptRate: number;
  overallConversionRate: number;
  periodStart: string;
  periodEnd: string;
}

export interface MerchantFunnel {
  projectId: string;
  projectName: string;
  chainId: number;
  tokenAddress: string;
  tokenSymbol: string;
  funnel: ConversionFunnel;
}

export interface AnalyticsFunnelResponse {
  funnel: MerchantFunnel[];
  periodStart: string;
  periodEnd: string;
  days: number;
}

// ── Live events (src/api/websocket.rs) ──────────────────────

/** One message on the events channel, as WsEvent serialises
 * it: a tagged union over ping, heartbeat, event and lagged. */
export type WsEvent =
  | { type: 'ping'; at_unix: number }
  | { type: 'heartbeat'; at_unix: number }
  | { type: 'event'; topic: string; payload: string }
  | { type: 'lagged'; skipped: number };

// ── Platform collector Safe proposal (src/api/health_routes.rs) ──

/** The Safe Transaction Builder bundle is served as one JSON
 * value; the screen renders it exactly as served, field by
 * field through its JSON text, never re-shaped. */
export type SafeProposalBundle = Record<string, unknown>;

export interface SafeProposalRequest {
  chainId: number;
}

export interface SafeProposalResponse {
  chainId: number;
  safe: string;
  proposal: SafeProposalBundle;
}

// ── Unified checkout creation (src/api/unified_checkout.rs) ──

export interface CreateUnifiedCheckoutRequest {
  paymentId: string;
  fiatInvoiceId: string;
}

/** The created unified checkout record, exactly as
 * unified_json serves it (the public read adds its options). */
export interface CreatedUnifiedCheckout {
  id: string;
  projectId: string;
  paymentId: string;
  fiatInvoiceId: string;
  status: string;
  closedVia: string | null;
  closedBy: string | null;
  closedAt: string | null;
  checkoutLink: string;
  qrPayload: string;
  createdAt: string;
}

// ── Off-ramp operator views (src/api/offramp.rs) ────────────

/** The single-job read wraps the same job shape the jobs list
 * serves (types/offramp.ts), under its own key. */
export interface OfframpJobResponse {
  job: import('./offramp').OfframpJob;
}
