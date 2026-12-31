// API types for the wallet-registry area (story N4). Split out of
// lib/api/types.ts (packet REG-SPLIT): pages and hooks import every
// type from the lib/api/types barrel, never from this file directly.

// Wallet-registry shapes (story N4): the registry entries, the fee
// pulls and the registry audit, exactly as src/api/wallet_registry.rs
// serves them — the entry handler adds verificationLabel and
// statusName to the entry's own camelCase serialization
// (WalletEntry in src/wallet_registry.rs, FeePullRecord in
// src/wallet_registry/allowance.rs, RegistryAuditEntry in the same
// file). Amounts are minor-unit JSON numbers exactly as served; the
// screen renders them as served and never recomputes a fee.
export type WalletRegistryKind =
  | { kind: 'stablecoin'; chain: string }
  | { kind: 'fiat'; rail: string };
export type WalletRegistryVerification =
  | { evidence: 'none' }
  | { evidence: 'attestation'; by: string; at: number }
  | { evidence: 'bankEvidence'; evidenceRef: string; at: number };
export type WalletRegistryScope =
  | { scope: 'operator'; tenantId?: string | null }
  | { scope: 'merchant'; merchantId: string; tenantId?: string | null };
export interface WalletRegistryEntry {
  id: string;
  scope: WalletRegistryScope;
  kind: WalletRegistryKind;
  identifier: string;
  currency: string;
  status: string;
  verification: WalletRegistryVerification;
  limitMinor?: number | null;
  allowanceCapMinor?: number | null;
  allowanceRemainingMinor?: number | null;
  allowanceReportingEnabled: boolean;
  feeSweepThresholdMinor?: number | null;
  feeSweepHardCapMinor?: number | null;
  policyEpoch: number;
  verificationLabel: string;
  statusName: string;
}
export interface WalletRegistryWalletsResponse {
  wallets: WalletRegistryEntry[];
}
export interface RegisterWalletRegistryRequest {
  id: string;
  kind: WalletRegistryKind;
  identifier: string;
  currency: string;
}
export interface VerifyWalletRegistryRequest {
  verification: WalletRegistryVerification;
}
export interface WalletRegistryStatusRequest {
  status: string;
}
export interface WalletRegistryAllowanceRequest {
  capMinor: number;
}
export interface WalletRegistryFx {
  provider: string;
  rateDate: string;
  fetchedAt: number;
  rate: string;
}
export interface WalletRegistryFeeSettlement {
  sweepTxRef: string;
  settledAt: number;
}
export interface WalletRegistryFeePull {
  seq: number;
  tenantId?: string | null;
  walletId: string;
  payerParty: string;
  merchantId?: string | null;
  invoiceId?: string | null;
  amountMinor: number;
  fx?: WalletRegistryFx | null;
  source: string;
  settlement?: WalletRegistryFeeSettlement | null;
  at: number;
}
export interface WalletRegistryFeePullsResponse {
  feePulls: WalletRegistryFeePull[];
}
export interface WalletRegistryAuditEntry {
  seq: number;
  tenantId?: string | null;
  actor: string;
  action: string;
  walletId: string;
  at: number;
  detail: string;
}
export interface WalletRegistryAuditResponse {
  audit: WalletRegistryAuditEntry[];
}
