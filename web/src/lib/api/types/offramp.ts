// API types for the offramp area. Split out of lib/api/types.ts
// (packet REG-SPLIT): pages and hooks import every type from the
// lib/api/types barrel, never from this file directly.

// Off-ramp shapes (packet F5): the exchange connection (with its
// maker-checker pending change), the contract-wallet balances, and
// the conversion jobs with their seven stages. Field names are the
// API's own camelCase serializations (connection_json / job_json in
// src/api/offramp_connection.rs and src/api/offramp.rs, and the
// balances handler's row shape). Fiat amounts are minor-unit JSON
// numbers, exactly as the API sends them; the pages format them
// with the same String(...) conversion the retired pages used.
export interface OfframpPendingChange {
  bankWalletEntryId?: string | null;
  exchangeBankId?: string | null;
  apiKeyRef?: string | null;
  proposedBy?: string | null;
  /** Unix seconds when an approved change takes effect; null while
   * the change still waits for its second-member approval. */
  effectiveAt?: number | null;
}
export interface OfframpConnection {
  id: string;
  exchangeProfile: string;
  baseUrl: string;
  apiKeyRef: string;
  bankWalletEntryId: string;
  exchangeBankId: string;
  fiatCurrency: string;
  sellRule: string;
  limitFloorRate?: string | null;
  dailyCapMinor?: number | null;
  status: string;
  pendingChange?: OfframpPendingChange | null;
}
export interface OfframpConnectionResponse {
  connection: OfframpConnection;
}
export interface SaveOfframpConnectionRequest {
  exchangeProfile: string;
  baseUrl: string;
  apiKeyRef: string;
  bankWalletEntryId: string;
  exchangeBankId: string;
  fiatCurrency: string;
  sellRule: string;
  limitFloorRate: string | null;
  dailyCapMinor: null;
}
export interface OfframpBalance {
  entryId: string;
  asset: string;
  network: string;
  walletAddress: string;
  chainId?: number | null;
  tokenAddress?: string | null;
  decimals?: number | null;
  rawBalanceMinor?: number | null;
  availableBalanceMinor?: number | null;
  note?: string;
}
export interface OfframpBalancesResponse {
  balances: OfframpBalance[];
}
export interface OfframpJob {
  id: string;
  projectId: string;
  walletEntryId: string;
  walletAddress: string;
  chainId: number;
  asset: string;
  network: string;
  decimals: number;
  amountMinor: number;
  fiatCurrency: string;
  stage: string;
  failedStage?: string | null;
  failureReason?: string | null;
  depositAddress: string;
  depositMemo?: string | null;
  estimateRate?: string | null;
  estimateFiatMinor?: number | null;
  estimateFeeMinor?: number | null;
  transferTxHash?: string | null;
  exchangeDepositId?: string | null;
  creditedAmountMinor?: number | null;
  sellOrderId?: string | null;
  grossFiatMinor?: number | null;
  tradingFeeFiatMinor?: number | null;
  netFiatMinor?: number | null;
  withdrawalId?: string | null;
  withdrawalFeeFiatMinor?: number | null;
  finalFiatMinor?: number | null;
  createdAt: number;
  updatedAt: number;
}
export interface OfframpJobsResponse {
  jobs: OfframpJob[];
}
export interface OfframpTransfer {
  walletAddress: string;
  tokenAddress: string;
  to: string;
  amountMinor: number;
  chainId: number;
  calldata: string;
}
export interface CreateOfframpJobRequest {
  walletEntryId: string;
  amountMinor?: number;
  percent?: number;
}
export interface CreateOfframpJobResponse {
  job: OfframpJob;
  transfer: OfframpTransfer;
}
export interface RecordOfframpTransferResponse {
  job: OfframpJob;
}
