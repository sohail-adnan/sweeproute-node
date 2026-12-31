// API types for the collector area. Split out of lib/api/types.ts
// (packet REG-SPLIT): pages and hooks import every type from the
// lib/api/types barrel, never from this file directly.

export type CollectorAuditEntry = Record<string, unknown>;
export interface CollectorAuditResponse {
  entries: CollectorAuditEntry[];
}
export interface VetoCollectorRequest {
  chainId: number;
  epoch: number;
}
export interface VetoCollectorResponse {
  vetoed: boolean;
  chainId: number;
  epoch: number;
}
