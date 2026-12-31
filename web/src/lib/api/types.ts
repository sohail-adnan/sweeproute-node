// API response types — the single source for response shapes (DESIGN
// rule 6.1). Pages and hooks import from here; an interface describing
// an API response anywhere else is a defect. End state: this file is
// GENERATED from the node's Rust types (ts-rs export, diff-checked in
// CI) by a follow-up backend packet; until then it is maintained here,
// in this one file, and reconciled against the real routes in each
// page-port packet.

export interface UserInfo {
  id?: string;
  email: string;
  role?: string;
  totpEnabled?: boolean;
}

export interface TenantInfo {
  name?: string;
  mode?: string;
  operatorCollector?: string;
}

export interface OverviewResponse {
  user?: UserInfo;
  tenant?: TenantInfo;
}

export interface Project {
  id: string;
  name: string;
  recipientAddress: string;
  feePayerMode: string;
  webhookUrl?: string | null;
  operatorFeeBps: number;
  disabledAt?: string | null;
}

export interface ProjectsResponse {
  projects: Project[];
}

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

export interface SweepSetting {
  id: string;
  projectId: string;
  chainId: number;
  tokenAddress: string;
  tokenSymbol: string;
  tokenDecimals: number;
  addressActivationBalance: string;
  minSweepAmount: string;
  maxSweepWaitSecs: number;
  feeStatus: string;
  contractRateBps: number;
  lastSweptAt?: string | null;
  updatedAt?: string;
}

export interface SweepSettingsResponse {
  settings: SweepSetting[];
}

export interface HealthResponse {
  status?: string;
  postgres?: boolean;
  custody?: string;
  /** Chain ids with a factory configured; present on the detailed
   * (signed-in) health body only. */
  chains?: number[];
}

export interface CloudStatusResponse {
  healthy?: boolean;
  mode?: string;
  activeEndpoint?: string | null;
  endpoints?: string[];
}

// Auth shapes (packet F1): the boot probe and the standalone Setup /
// Login forms. setup-status derives the user from the session cookie
// server-side; the browser stores no signed-in flag (the retired
// shell's boot contract, kept verbatim).
export interface SetupStatusResponse {
  initialized: boolean;
  requiresSetupToken: boolean;
  user: UserInfo | null;
  canRefresh: boolean;
}

export interface LoginRequest {
  email: string;
  password: string;
  totpCode?: string;
}

export interface LoginResponse {
  user: UserInfo;
}

// Forgot password (story U1): request queues the reset email through
// the outbox and always answers the same generic message; complete
// claims the code atomically server-side. The code itself is never
// part of a response and is never stored by the browser.
export interface PasswordResetRequest {
  email: string;
}

export interface PasswordResetCompleteRequest {
  token: string;
  newPassword: string;
}

export interface SetupRequest {
  setupToken: string;
  tenantName: string;
  mode: string;
  operatorCollector?: string;
  email: string;
  password: string;
}

export interface SetupResponse {
  tenant: TenantInfo;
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

// Merchants and Projects shapes (packet F3): project creation (the
// API key and webhook secret are returned once, at creation only),
// the enable/disable action answer, and the sweep-settings save.
// Field names are the API's own camelCase serializations
// (ProjectRecord / SweepSettingRecord in the node's db records, the
// merchant handlers' json! shapes).
export interface CreateProjectRequest {
  name: string;
  recipientAddress: string;
  webhookUrl?: string;
  feePayerMode: string;
  operatorFeeBps: number;
}

export interface CreateProjectResponse {
  project: Project;
  apiKey: string;
  webhookSecret: string;
}

export interface ProjectActionResponse {
  project: Project;
  openDeposits: number;
  paidDeposits: number;
  message: string;
}

export interface SaveSweepSettingsRequest {
  chainId: number;
  minSweepAmount: string;
  addressActivationBalance: string;
  maxSweepWaitSecs: number;
  feeStatus: string;
  contractRateBps: number;
}

export interface SaveSweepSettingsResponse {
  setting: SweepSetting;
}

// Overview remainders, Connect and Admin shapes (packet F4): alerts,
// backup status, the platform-collector audit and veto, the API-key
// rotation answer, the webhook save, webhook deliveries, the user
// list and invite, and the account security calls (change password,
// two-factor setup / verify / disable). Field names are the API's own
// camelCase serializations (Alert / BackupStatus / WebhookDeliveryRecord
// / UserSummary in the node's records, the handlers' json! shapes).
export interface AlertRow {
  kind: string;
  severity: string;
  message: string;
}

export interface AlertsResponse {
  alerts: AlertRow[];
}

export interface BackupStatusResponse {
  directory: string;
  newestFile?: string | null;
  newestAgeSecs: number | null;
  maxAgeSecs?: number;
  fresh: boolean;
  verified: boolean;
  detail: string;
}

/** One announced platform-collector change. The audit log is
 * append-only JSON lines; the entry shape is the cloud's, so the
 * page reads the event name defensively and shows the raw record. */
export type CollectorAuditEntry = Record<string, unknown>;

export interface CollectorAuditResponse {
  entries: CollectorAuditEntry[];
}

export interface VetoCollectorRequest {
  chainId: number;
  epoch: number;
}

export interface VetoCollectorResponse {
  vetoed: boolean;
  chainId: number;
  epoch: number;
}

export interface RotateApiKeyResponse {
  apiKey: string;
  message: string;
}

export interface UpdateWebhookRequest {
  webhookUrl: string | null;
  rotateSecret: boolean;
}

export interface UpdateWebhookResponse {
  project: Project;
  webhookSecret?: string;
}

export interface WebhookDelivery {
  id: string;
  projectId: string;
  eventType: string;
  attempts: number;
  status: string;
  lastHttpStatus?: number | null;
  lastError?: string | null;
}

export interface DeliveriesResponse {
  deliveries: WebhookDelivery[];
}

export interface UserSummary {
  id?: string;
  email: string;
  role: string;
  totpEnabled: boolean;
}

export interface UsersResponse {
  users: UserSummary[];
}

export interface InviteUserRequest {
  email: string;
  password: string;
  role: string;
}

export interface ChangePasswordRequest {
  currentPassword: string;
  newPassword: string;
}

export interface MessageResponse {
  message: string;
}

export interface TotpSetupRequest {
  password: string;
  currentCode?: string;
}

export interface TotpSetupResponse {
  base32Secret: string;
  otpauthUri?: string;
  pending?: boolean;
}

export interface TotpVerifyRequest {
  code: string;
}

export interface TotpDisableRequest {
  password: string;
  code: string;
}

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

export interface SecretEntrySummary {
  name: string;
  path: string;
  createdUnix?: number | null;
  expiresUnix?: number | null;
}

export interface SecretsListResponse {
  secrets: SecretEntrySummary[];
  total: number;
  limit: number;
  offset: number;
  badEntries: string[];
}

export interface RevealSecretRequest {
  name: string;
  totpCode: string;
}

export interface RevealSecretResponse {
  name: string;
  path: string;
  value: string;
}

export interface UpdateSecretRequest {
  name: string;
  value: string;
}

export interface UpdateSecretResponse {
  name: string;
  path: string;
  updated: boolean;
}

export interface RbacPermission {
  resource: string;
  action: string;
}

export interface RbacMeResponse {
  role: string;
  permissions: RbacPermission[];
}

export interface RbacRoleSummary {
  id: string;
  label: string;
  scope: 'tenant' | 'project';
  description: string;
  grantedCount: number;
}

export interface RbacRolesResponse {
  roles: RbacRoleSummary[];
}

export interface RbacRoleDetailResponse {
  role: Omit<RbacRoleSummary, 'grantedCount'>;
  granted: RbacPermission[];
  available: RbacPermission[];
}

export interface RbacPolicyTuple {
  scope: string;
  role: string;
  domain: string;
  resource: string;
  action: string;
}

export interface RbacPoliciesResponse {
  policies: RbacPolicyTuple[];
}

export interface RbacMembership {
  userId: string;
  projectId: string;
  projectName: string;
  role: string;
}

export interface RbacAssignmentProject {
  id: string;
  name: string;
}

export interface RbacAssignmentsResponse {
  users: UserSummary[];
  memberships: RbacMembership[];
  projects: RbacAssignmentProject[];
}

export interface RbacAuditEvent {
  id: number | string;
  userId?: string | null;
  action: string;
  details: Record<string, unknown>;
  createdAt: string;
}

export interface RbacAuditResponse {
  events: RbacAuditEvent[];
}
