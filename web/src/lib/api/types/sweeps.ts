// API types for the sweeps area. Split out of lib/api/types.ts
// (packet REG-SPLIT): pages and hooks import every type from the
// lib/api/types barrel, never from this file directly.

export interface SweepBatch {
  id: string;
  chainId: number;
  status: string;
  factoryAddress?: string | null;
  calldata?: string | null;
  totalGross: string;
  txHash?: string | null;
  itemCount: number;
}
export interface SweepsResponse {
  batches: SweepBatch[];
}
export interface SweepTriggerResponse {
  queued: boolean;
}
export interface WatcherChain {
  chainId: number;
  rpcConfigured: boolean;
  confirmationsRequired: number;
  lastProcessedBlock: number;
  lastError?: string | null;
  integrityVerified: boolean;
  integrityError?: string | null;
}
export interface WatcherStatusResponse {
  chains: WatcherChain[];
}
export interface EscrowApiRow {
  chainId: number;
  factory: string;
  beneficiary: string;
  label: string;
  tokenSymbol: string;
  tokenDecimals: number;
  /** Escrowed balance in smallest units; null when the read is unavailable. */
  pending: string | null;
  rpcConfigured: boolean;
  readError?: string | null;
}
export interface EscrowResponse {
  rows: EscrowApiRow[];
}
