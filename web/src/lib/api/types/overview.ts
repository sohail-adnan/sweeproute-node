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
