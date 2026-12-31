// API types for the payments area. Split out of lib/api/types.ts
// (packet REG-SPLIT): pages and hooks import every type from the
// lib/api/types barrel, never from this file directly.

export interface PaymentSplit {
  gross: string;
  merchant: string;
  operator: string;
  platform: string;
}
export interface Payment {
  id: string;
  projectId?: string;
  status: string;
  baseAmount?: string;
  expectedAmount?: string;
  receivedAmount?: string;
  remainingAmount?: string;
  depositAddress?: string;
  tokenAddress?: string;
  netAmount?: string;
  operatorFee?: string;
  platformFee?: string;
  tokenDecimals?: number;
  tokenSymbol?: string;
  orderId?: string;
  chainId?: number;
  feePayerMode?: string;
  confirmations?: number;
  expiresAt?: string;
  createdAt?: string;
  split?: PaymentSplit;
}
export interface PaymentsResponse {
  payments: Payment[];
}
// Money shapes (packet F2): invoice creation, sweep batches, the
// chain watcher and the escrow rows. Field names are the API's own
// camelCase serializations (PaymentRecord / SweepBatchRecord in the
// node's db records, the watcher and escrow handlers' json! shapes).
export interface CreatePaymentRequest {
  projectId: string;
  chainId: number;
  orderId: string;
  baseAmount: string;
}
export interface CreatePaymentResponse {
  payment: Payment;
  checkoutUrl: string;
}
