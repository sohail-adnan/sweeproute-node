// API types for the settings area (story N9): the central
// configuration surface. Split out of lib/api/types.ts (packet
// REG-SPLIT): pages and hooks import every type from the
// lib/api/types barrel, never from this file directly.

export interface ConfigSurfaceEntry {
  key: string;
  group: string;
  kind: 'string' | 'integer' | 'boolean';
  secret: boolean;
  isSet: boolean;
  value: string | null;
  source: 'environment' | 'file' | 'default';
  pendingValue: string | null;
  pendingSet: boolean | null;
  appliesAt: string;
  writable: boolean;
  writeBlockedReason: string | null;
}
export interface ExcludedConfigGroup {
  id: string;
  label: string;
  keys: string[];
  reason: string;
}
export interface ConfigSurfaceResponse {
  configFile: string | null;
  entries: ConfigSurfaceEntry[];
  excludedGroups: ExcludedConfigGroup[];
}
export interface UpdateConfigValueRequest {
  key: string;
  value: string;
}
