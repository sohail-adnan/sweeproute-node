// API types for the integrations area (story N6). Split out of
// lib/api/types.ts (packet REG-SPLIT): pages and hooks import
// every type from the lib/api/types barrel, never from this file
// directly. Every shape below mirrors the JSON its handler in
// src/api/ serves — field for field, nullability included — so a
// screen can render a served value exactly as the node sent it
// and never has to invent one.

// ── Whop (src/api/whop_gateway.rs, payout.rs, refund.rs) ─────

export interface WhopConnection {
  id: string;
  projectId: string;
  accountId: string;
  apiKeyRef: string;
  webhookSecretRef: string;
  category: string;
  categoryNote: string | null;
  status: string;
  termsVersion: number;
  termsAcknowledgedAt: string;
  createdAt: string;
}

export interface WhopPublishedFees {
  cardDomestic: string;
  cardInternationalExtra: string;
  currencyConversionExtra: string;
  disputeFee: string;
  settlement: string;
  note: string;
}

/** The payout target the connection view serves: the project's
 *  provisioned wallet, or null when the project has none yet.
 *  Display only — it is never a money path. */
export interface WhopPayoutTarget {
  address: string;
  asset: string;
  network: string;
  steps: string[];
  warnings: string[];
}

export interface WhopConnectionResponse {
  connection: WhopConnection | null;
  disclosure: string;
  disclosureVersion: number;
  publishedFees: WhopPublishedFees;
  payoutTarget: WhopPayoutTarget | null;
}

export interface WhopConnectRequest {
  accountId: string;
  apiKeyRef: string;
  webhookSecretRef: string;
  category: string;
  termsAcknowledged: boolean;
}

export interface WhopDisconnectResponse {
  disconnected: boolean;
}

export interface WhopGatewaySession {
  id: string;
  projectId: string;
  connectionId: string;
  unifiedCheckoutId: string;
  fiatInvoiceId: string;
  checkoutConfigurationId: string | null;
  whopPaymentId: string | null;
  amountMinor: number;
  currency: string;
  purchaseUrl: string | null;
  status: string;
  createdAt: string;
}

export interface WhopSessionsResponse {
  sessions: WhopGatewaySession[];
}

export interface WhopLedgerEvent {
  id: string;
  projectId: string;
  sessionId: string | null;
  kind: string;
  providerObjectId: string | null;
  amountMinor: number | null;
  currency: string | null;
  disputeStatus: string | null;
  origin: string;
  detail: string | null;
  createdAt: string;
}

export interface WhopLedgerResponse {
  events: WhopLedgerEvent[];
}

export interface WhopPayoutReceipt {
  id: string;
  connectionId: string;
  projectId: string;
  txHash: string;
  logIndex: number;
  amountMinor: string;
  asset: string;
  network: string;
  fromAddress: string;
  toAddress: string;
  createdAt: string;
}

export interface WhopPayoutReceiptsResponse {
  receipts: WhopPayoutReceipt[];
}

export interface WhopConnectionsResponse {
  connections: WhopConnection[];
}

export interface WhopRefundResponse {
  session: WhopGatewaySession;
  providerRefundedTotalMinor: number | null;
}

// ── Shopify (src/api/shopify.rs) ─────────────────────────────

export interface ShopifyRecentOrder {
  shopifyOrderId: string;
  status: string;
  paymentId: string | null;
  detail: string | null;
}

export interface ShopifyShop {
  shop: string;
  status: string;
  scopes: string | null;
  connected: boolean;
  tokenExpiresAt: number | null;
  linkedProjectId: string | null;
  chainId: number | null;
  invoicesCreated: number;
  recentOrders: ShopifyRecentOrder[];
}

export interface ShopifyStatusResponse {
  configured: boolean;
  shops: ShopifyShop[];
}

export interface ShopifyLinkRequest {
  shop: string;
  projectId: string;
  chainId: number;
}

export interface ShopifyShopResponse {
  shop: string;
  status: string;
  scopes: string | null;
  connected: boolean;
  tokenExpiresAt: number | null;
  linkedProjectId: string | null;
  chainId: number | null;
}

// ── Card on-ramp (src/api/card_onramp.rs) ────────────────────

export interface CardOnrampConfigRequest {
  providerId: string;
  environment: string;
  providerBaseUrl: string;
  webhookSecret: string;
  apiKey: string;
}

export interface CardOnrampConfigResponse {
  providerId: string;
  environment: string;
  providerBaseUrl: string;
  configured: boolean;
}

export interface CardOnrampCreateSessionRequest {
  id: string;
  amountCents: number;
  currency: string;
}

export interface CardOnrampSimpleSession {
  id: string;
  amountCents: number;
  currency: string;
  status: string;
}

// ── On-ramp embed sessions (src/api/onramp_embed.rs) ─────────

/** One embedded on-ramp session exactly as the read routes serve
 *  it. The claim fields are the provider's claim only: arrival is
 *  confirmed on chain by the watcher, so a session whose arrival
 *  is not confirmed is not delivered, whatever its status says. */
export interface OnrampEmbedSession {
  id: string;
  unifiedCheckoutId: string;
  paymentId: string;
  projectId: string;
  provider: string;
  providerOrderId: string | null;
  destinationAddress: string;
  chainId: number;
  tokenAddress: string;
  asset: string;
  fiatCurrency: string;
  fiatAmountMinor: number;
  expectedCryptoMinor: string;
  deliveredCryptoMinor: string | null;
  providerClaimedMinor: string | null;
  claimMismatch: boolean;
  feeBearer: string;
  status: string;
  arrivalTxHash: string | null;
  arrivalConfirmed: boolean;
  settledUnarrived: boolean;
  reorgAfterClose: boolean;
  excessMinor: string | null;
  shortfallMinor: string | null;
  expiresAt: string;
  createdAt: string;
}

// ── Smart bridge (src/api/smart_bridge.rs) ───────────────────

export interface BridgePolicy {
  maxSpreadBps: number;
  maxQuoteWindowSecs: number;
}

export interface BridgeQuoteRequest {
  amountIn: string;
  amountOutMin: string;
  providerFee: string;
  reportedSpreadBps: number;
  expiryTs: number;
  provider: string;
}

export interface BridgeValidation {
  effectiveSpreadBps: number;
  validatedAtTs: number;
  testOnly: boolean;
  provider: string;
}

// ── Remote patch (src/api/remote_patch.rs) ───────────────────

export interface RemotePatchRow {
  id: string;
  version: string;
  status: string;
}

export interface RemotePatchListResponse {
  patches: RemotePatchRow[];
  currentVersion: string | null;
  currentChecksum: string | null;
  killSwitchEngaged: boolean;
}

export interface RemotePatchOfferRequest {
  version: string;
  checksum: string;
  signature: string;
  /** The patch payload, base64 exactly as the manifest carries it. */
  payload: string;
  defectFingerprint?: string;
}

export interface RemotePatchOfferResponse {
  id: string;
  status: string;
}

export interface PatchTotpRequest {
  totpCode: string;
}

export interface PatchActionResponse {
  id: string;
  status: string;
  currentVersion?: string | null;
}

export interface KillSwitchRequest {
  totpCode: string;
  engaged: boolean;
}

export interface KillSwitchResponse {
  killSwitchEngaged: boolean;
}
