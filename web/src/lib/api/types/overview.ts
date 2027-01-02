// API types for the overview area. Split out of lib/api/types.ts
// (packet REG-SPLIT): pages and hooks import every type from the
// lib/api/types barrel, never from this file directly.

export interface UserInfo {
  id?: string;
  email: string;
  role?: string;
  totpEnabled?: boolean;
}
export interface TenantInfo {
  name?: string;
  mode?: string;
  operatorCollector?: string;
}
export interface OverviewResponse {
  user?: UserInfo;
  tenant?: TenantInfo;
}

// ── Analytics totals (N-UI1, src/analytics.rs + src/analytics_engine.rs) ──

/** The range view control for the analytics block: a view
 *  selection only, never stored state. */
export type AnalyticsRange = '7d' | '30d' | '90d' | 'all';

/** One totals group from GET /api/analytics/totals. Money fields
 *  are decimal strings of integer minor units, exact end to end. */
export interface AnalyticsTotalsGroup {
  projectId?: string | null;
  tokenSymbol: string;
  tokenDecimals: number;
  volume: string;
  count: number;
  paidCount: number;
  expiredCount: number;
  operatorCommission: string;
  platformCommission: string;
}

export interface AnalyticsTotalsResponse {
  rangeDays: number | null;
  groups: AnalyticsTotalsGroup[];
}
