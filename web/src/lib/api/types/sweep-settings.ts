// API types for the sweep-settings area. Split out of lib/api/types.ts
// (packet REG-SPLIT): pages and hooks import every type from the
// lib/api/types barrel, never from this file directly.

export interface SweepSetting {
  id: string;
  projectId: string;
  chainId: number;
  tokenAddress: string;
  tokenSymbol: string;
  tokenDecimals: number;
  addressActivationBalance: string;
  minSweepAmount: string;
  maxSweepWaitSecs: number;
  feeStatus: string;
  contractRateBps: number;
  lastSweptAt?: string | null;
  updatedAt?: string;
}
export interface SweepSettingsResponse {
  settings: SweepSetting[];
}
export interface SaveSweepSettingsRequest {
  chainId: number;
  minSweepAmount: string;
  addressActivationBalance: string;
  maxSweepWaitSecs: number;
  feeStatus: string;
  contractRateBps: number;
}
export interface SaveSweepSettingsResponse {
  setting: SweepSetting;
}
