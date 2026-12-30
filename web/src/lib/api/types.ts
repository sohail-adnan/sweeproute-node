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
  name?: string;
  disabledAt?: string | null;
  webhookUrl?: string;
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
  status: string;
  expectedAmount?: string;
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

export interface SweepSettingsResponse {
  settings: Array<Record<string, unknown>>;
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
