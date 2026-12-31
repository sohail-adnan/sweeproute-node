// API types for the health area. Split out of lib/api/types.ts
// (packet REG-SPLIT): pages and hooks import every type from the
// lib/api/types barrel, never from this file directly.

export interface HealthResponse {
  status?: string;
  postgres?: boolean;
  custody?: string;
  /** Chain ids with a factory configured; present on the detailed
   * (signed-in) health body only. */
  chains?: number[];
}
