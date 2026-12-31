// API types for the card-onramp area. Split out of lib/api/types.ts
// (packet REG-SPLIT): pages and hooks import every type from the
// lib/api/types barrel, never from this file directly.

export interface CardOnrampSession {
  id: string;
  unifiedCheckoutId: string;
  paymentId: string;
  projectId: string;
  provider: string;
  destinationAddress: string;
  chainId: number;
  asset: string;
  fiatCurrency: string;
  fiatAmountMinor: number;
  expectedCryptoMinor: string;
  feeBearer: string;
  status: string;
  expiresAt: string;
  createdAt: string;
}
export interface CardOnrampSessionResponse {
  session: CardOnrampSession;
  provider: string;
  widgetUrl: string;
  widgetExpiresAt?: string | null;
  feeBearer: string;
  providerFeeNote: string;
}
