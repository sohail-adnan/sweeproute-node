// API types for the secrets area. Split out of lib/api/types.ts
// (packet REG-SPLIT): pages and hooks import every type from the
// lib/api/types barrel, never from this file directly.

export interface SecretEntrySummary {
  name: string;
  path: string;
  createdUnix?: number | null;
  expiresUnix?: number | null;
}
export interface SecretsListResponse {
  secrets: SecretEntrySummary[];
  total: number;
  limit: number;
  offset: number;
  badEntries: string[];
}
export interface RevealSecretRequest {
  name: string;
  totpCode: string;
}
export interface RevealSecretResponse {
  name: string;
  path: string;
  value: string;
}
export interface UpdateSecretRequest {
  name: string;
  value: string;
}
export interface UpdateSecretResponse {
  name: string;
  path: string;
  updated: boolean;
}
