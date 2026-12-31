// API types for the whop area. Split out of lib/api/types.ts
// (packet REG-SPLIT): pages and hooks import every type from the
// lib/api/types barrel, never from this file directly.

export interface WhopSession {
  id: string;
  unifiedCheckoutId: string;
  fiatInvoiceId: string;
  status: string;
  amountFiatMinor?: number;
  currency?: string;
  purchaseUrl?: string | null;
}
export interface WhopSessionResponse {
  session: WhopSession;
  purchaseUrl?: string | null;
  providerFees?: {
    domesticCard?: string;
    internationalCard?: string;
    note?: string;
  };
  feeNote?: string;
}
