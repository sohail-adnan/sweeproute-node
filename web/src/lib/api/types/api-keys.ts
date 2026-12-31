// API types for the api-keys area. Split out of lib/api/types.ts
// (packet REG-SPLIT): pages and hooks import every type from the
// lib/api/types barrel, never from this file directly.

export interface RotateApiKeyResponse {
  apiKey: string;
  message: string;
}
