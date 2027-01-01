// API types for the foundation payouts area (packet E8). Split
// out of lib/api/types.ts (packet REG-SPLIT): pages and hooks
// import every type from the lib/api/types barrel, never from
// this file directly. Every shape mirrors the JSON served by
// src/api/foundation_payouts.rs — field for field, nullability
// included.

export type PayoutStatus = 'draft' | 'approved';

export interface Payout {
  id: string;
  tenantId: string;
  projectId: string;
  chainId: number;
  tokenAddress: string;
  tokenSymbol: string;
  tokenDecimals: number;
  amount: string;
  recipientAddress: string;
  recipientChecksum: string;
  makerUserId: string;
  approverUserId: string | null;
  status: PayoutStatus | string;
  idempotencyKey: string;
  txHash: string | null;
  createdAt: string;
  approvedAt: string | null;
  updatedAt: string;
}

export interface PayoutListResponse {
  payouts: Payout[];
  count: number;
}

export interface CreatePayoutRequest {
  projectId: string;
  chainId: number;
  tokenAddress: string;
  tokenSymbol: string;
  tokenDecimals: number;
  amount: string;
  recipientAddress: string;
  idempotencyKey: string;
}

export interface PayoutProjectRequest {
  projectId: string;
}

export interface IssuePayoutOtpResponse {
  payoutId: string;
  otpCode?: string;
  expiresAt: string;
  delivery: string;
}

export interface ApprovePayoutRequest {
  projectId: string;
  otpCode: string;
}
