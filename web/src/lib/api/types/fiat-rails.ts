// API types for the fiat-rails area (story N5). Split out of
// lib/api/types.ts (packet REG-SPLIT): pages and hooks import every
// type from the lib/api/types barrel, never from this file directly.

// Fiat-rail shapes (story N5): the rail routes of src/api/fiat/
// (mod.rs, rails.rs, upi_rails.rs, khqr_rails.rs, europe_rails.rs,
// spei_rails.rs, egypt_rails.rs, gulf_rails.rs), exactly as those
// handlers serve them. The in-memory rails share one payment view
// (invoiceId, rail, accountScope, amountMinor, currency, state,
// confirmationSource); the DB-backed UPI rail serves its invoices
// with a status and the node's own confirmation-state sentence.
// Fee state is part of those served shapes and of no other: a UPI
// invoice carries status fee_owed when its platform fee pull could
// not be recorded, and the screen renders that status as held and
// owed, never as confirmed. The Family B rails (KHQR, the Europe
// pack, SPEI, Egypt, Gulf, the EMVCo schemes and the SEPA statement
// match) serve no fee state at all today — their payment state is
// awaiting, claimed or confirmed only — so no type here invents
// one for them.

/** One region switch state, as GET /api/fiat/regions serves it:
 *  the region's wire name, whether it is effectively on, and where
 *  the decision came from (the cloud-signed config or the node's
 *  local fallback). Read-only on this console: the switches are
 *  edited in the cloud edition (story C3). */
export interface FiatRegionState {
  region: string;
  enabled: boolean;
  source: string;
}

export interface FiatRegionsResponse {
  regions: FiatRegionState[];
}

/** One rail's fee reality line inside a rail info answer. */
export interface FiatRailInfoEntry {
  rail: string;
  feeReality: string;
  displayName?: string;
  currency?: string;
  priceStatus?: string;
}

/** A rail info answer: the per-rail fee realities plus the
 *  confirmation-source labels the rail uses. SEPA's answer names
 *  its one rail in `rail` and its automatic confirmation source
 *  instead of the rails list; both shapes are served as-is. */
export interface FiatRailInfo {
  rail?: string;
  feeReality?: string;
  rails?: FiatRailInfoEntry[];
  claimSource?: string;
  confirmationSource?: string;
  automaticConfirmation?: boolean;
  automaticConfirmationSource?: string;
  parked?: { rail: string; country: string; reason: string }[];
}

/** The shared payment view of the in-memory rails: the record a
 *  claim or a confirm answers with, exactly as served. */
export interface FiatRailPayment {
  invoiceId: string;
  rail: string;
  merchantId?: string | null;
  accountScope: string;
  amountMinor?: number | null;
  currency?: string | null;
  fxRateRef?: string | null;
  state: string;
  confirmationSource?: string | null;
}

/** A built rail instruction or QR answer: the payload the payer
 *  scans or follows, plus the rail's fee reality, exactly as
 *  served. Fields differ per rail (an EPC payload for SEPA, an
 *  instruction object for SPEI and Egypt, bank fields for Gulf);
 *  the screen renders the fields the answer carries. */
export interface FiatRailInstruction {
  rail: string;
  payload?: string;
  qrSvg?: string;
  structuredReference?: string;
  feeReality?: string;
  currency?: string;
  accountScope?: string;
  state?: string;
  expiresAtMs?: number | null;
  instruction?: Record<string, unknown>;
  [key: string]: unknown;
}

/** A registered rail account answer, per rail: every rail answers
 *  its registration with its own fields, so the screen renders the
 *  fields the answer carries and invents none. */
export interface FiatRailRegistration {
  rail: string;
  [key: string]: unknown;
}

/** One SEPA statement-match answer: the entries the statement
 *  confirmed (full reference and amount match only) and the
 *  review queue of everything else, exactly as served. */
export interface FiatSepaMatchResult {
  confirmed: {
    invoiceId: string;
    merchantId?: string | null;
    amountMinor: number;
    currency: string;
    fxRateRef?: string | null;
    confirmationSource: string;
  }[];
  reviewQueue: { reason: string }[];
}

/** One UPI rail account (DB-backed), exactly as rail_account_json
 *  serves it. */
export interface FiatRailAccount {
  id: string;
  projectId?: string | null;
  accountScope: string;
  rail: string;
  vpa: string;
  payeeName: string;
  verificationStatus: string;
  verificationMethod?: string | null;
  verifiedBy?: string | null;
  verifiedAt?: string | null;
  createdAt: string;
}

export interface FiatRailAccountsResponse {
  railAccounts: FiatRailAccount[];
}

/** One UPI fiat invoice, exactly as invoice_json serves it. The
 *  status is the fee state as well as the payment state: fee_owed
 *  means the payment arrived but the platform fee pull failed, so
 *  the invoice is held and not confirmed; the node serves the
 *  plain-English confirmationState sentence alongside it. */
export interface FiatInvoice {
  id: string;
  projectId?: string | null;
  accountScope: string;
  externalRef: string;
  rail: string;
  amountFiatMinor: number;
  currency: string;
  amountUsdMicros: number;
  payeeName: string;
  payeeVpa: string;
  txnRef: string;
  status: string;
  confirmationState: string;
  upiPayload?: string | null;
  payerUtr?: string | null;
  confirmationMethod?: string | null;
  confirmedBy?: string | null;
  confirmedAt?: string | null;
  createdAt: string;
}

export interface FiatInvoicesResponse {
  invoices: FiatInvoice[];
}

export interface CreateFiatRailAccountRequest {
  rail: string;
  vpa: string;
  payeeName: string;
}

export interface CreateFiatInvoiceRequest {
  railAccountId: string;
  externalRef: string;
  amountFiatMinor: number;
  amountUsdMicros: number;
}

/** The SEPA statement-match body: the statement XML, its kind,
 *  and the expected invoices (id and minor amount; the node works
 *  out each invoice's structured reference itself). */
export interface FiatSepaMatchRequest {
  xml: string;
  kind: string;
  expectations: { invoiceId: string; amountMinor: number }[];
}

/** Exchange conversion status, exactly as GET
 *  /api/fiat/exchange/info serves it (packet E2): the adapter's
 *  environments are sandbox and test fixtures only, no live
 *  environment exists, no exchange client is configured, and
 *  `liveSandbox` carries the node's parked reason verbatim. A
 *  convert attempt is refused with that same reason (503), so no
 *  type here describes a conversion result. */
export interface FiatExchangeInfo {
  environments: string[];
  liveEnvironment: boolean;
  liveSandbox: string;
  clientConfigured: boolean;
}

/** One FX provider entry of GET /api/fiat/fx/info (packet E2):
 *  its wire name, its attribution line served verbatim, and
 *  whether it needs a key. */
export interface FiatFxProvider {
  name: string;
  attribution: string;
  keyRequired: boolean;
}

export interface FiatFxInfo {
  providers: FiatFxProvider[];
}

/** The fx/fetch body: one provider wire name and one base
 *  currency code, as the handler declares them. */
export interface FiatFxFetchRequest {
  provider: string;
  base: string;
}

/** One stored FX rate of the fx/fetch answer: the rate is the
 *  node's decimal string, rendered exactly as served — the
 *  screen never parses or recomputes it. */
export interface FiatFxRate {
  rateRef: string;
  provider: string;
  base: string;
  quote: string;
  rate: string;
  rateDate: string;
  fetchedAt: number;
}

export interface FiatFxFetchResponse {
  stored: FiatFxRate[];
}

/** The sandbox money body shared by the sandbox quote and the
 *  sandbox collection create (packet E2): a minor-unit amount
 *  and its currency, as the handlers declare them. */
export interface FiatSandboxMoneyRequest {
  amountMinor: number;
  currency: string;
}

/** The sandbox quote answer: the amount echoed back, the fee
 *  the node's own sandbox ledger worked out (feeMinor, served —
 *  never computed on the screen), and the sandbox flag. The
 *  quote is a sandbox price only: it confirms nothing and moves
 *  no money, so it carries no fee_owed or confirmation state. */
export interface FiatSandboxQuote {
  amountMinor: number;
  currency: string;
  feeMinor: number;
  sandbox: boolean;
}

/** The sandbox collection create body: the caller's own id plus
 *  the money fields. */
export interface FiatSandboxCollectionRequest extends FiatSandboxMoneyRequest {
  id: string;
}

/** One sandbox collection, exactly as transaction_json serves
 *  it. Its status is the sandbox ledger's own vocabulary —
 *  `pending`, or the only terminal outcome `simulated_failure`;
 *  there is no completed or settled sandbox state, and the
 *  `sandbox: true` flag marks it as a test record, never real
 *  money movement. */
export interface FiatSandboxCollection {
  id: string;
  amountMinor: number;
  currency: string;
  status: string;
  sandbox: boolean;
}

/** The free-form body of one rail write. Each rail's handler
 *  declares its own body with deny_unknown_fields, so the console
 *  builds exactly the fields of the picked rail's form — the body
 *  type is the field map the form produced, never a shared superset
 *  sent to every rail. */
export type FiatRailBody = Record<string, string | number | null>;
