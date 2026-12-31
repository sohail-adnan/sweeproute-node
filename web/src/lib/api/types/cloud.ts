// API types for the cloud area. Split out of lib/api/types.ts
// (packet REG-SPLIT): pages and hooks import every type from the
// lib/api/types barrel, never from this file directly.

export interface CloudStatusResponse {
  healthy?: boolean;
  mode?: string;
  activeEndpoint?: string | null;
  endpoints?: string[];
}
