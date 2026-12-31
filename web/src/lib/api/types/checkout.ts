// API types for the checkout area. Split out of lib/api/types.ts
// (packet REG-SPLIT): pages and hooks import every type from the
// lib/api/types barrel, never from this file directly.

import type { Payment } from './payments';

// Public checkout and unified checkout shapes (packet E1).
export interface PublicCheckoutResponse {
  payment: Payment;
}
export interface UnifiedCheckoutCryptoOption {
  rail: 'crypto';
  tokenSymbol: string;
  chainId: number;
  expectedAmount: string;
}
export interface UnifiedCheckoutFiatOption {
  rail: 'fiat';
  currency: string;
  amountFiatMinor: number;
}
export type UnifiedCheckoutOption = UnifiedCheckoutCryptoOption | UnifiedCheckoutFiatOption;
export interface UnifiedCheckout {
  id: string;
  projectId: string;
  paymentId: string;
  fiatInvoiceId: string;
  status: string;
  closedVia?: string | null;
  closedBy?: string | null;
  closedAt?: string | null;
  checkoutLink: string;
  qrPayload: string;
  createdAt: string;
  options: UnifiedCheckoutOption[];
}
export interface PublicUnifiedCheckoutResponse {
  checkout: UnifiedCheckout;
}
export interface ChooseUnifiedCryptoResponse {
  rail: 'crypto';
  depositAddress: string;
  expectedAmount: string;
  tokenSymbol: string;
  chainId: number;
  qrSvgUrl: string;
}
export interface ChooseUnifiedFiatResponse {
  rail: 'fiat';
  upiPayload: string;
  qrSvgUrl: string;
}
export type ChooseUnifiedRailResponse = ChooseUnifiedCryptoResponse | ChooseUnifiedFiatResponse;
