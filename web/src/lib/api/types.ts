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
  expectedAmount?: string;
  receivedAmount?: string;
  depositAddress?: string;
  netAmount?: string;
  operatorFee?: string;
  platformFee?: string;
  tokenDecimals?: number;
  tokenSymbol?: string;
  orderId?: string;
  chainId?: number;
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
}

export interface CloudStatusResponse {
  healthy?: boolean;
  mode?: string;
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
