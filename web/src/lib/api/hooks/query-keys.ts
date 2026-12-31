// Query keys for every API hook (packet REG-SPLIT split of
// lib/api/hooks.ts). TanStack Query hooks are the only way pages
// read API data (DESIGN section 6): keys are centralised here;
// mutations live in the per-area hook files and invalidate the
// affected keys, never hand-wired in pages.

export const queryKeys = {
  overview: ['overview'] as const,
  projects: ['projects'] as const,
  project: (projectId: string) => ['projects', projectId, 'detail'] as const,
  payments: ['payments'] as const,
  sweepSettings: (projectId: string) => ['projects', projectId, 'sweep-settings'] as const,
  cloudStatus: ['cloud-status'] as const,
  regionSwitches: (operatorId: string) => ['cloud', 'region-switches', operatorId] as const,
  credentialHealth: ['cloud', 'credential-health'] as const,
  health: ['health'] as const,
  setupStatus: ['setup-status'] as const,
  sweeps: ['sweeps'] as const,
  watcherStatus: ['watcher-status'] as const,
  escrow: ['escrow'] as const,
  alerts: ['alerts'] as const,
  backupStatus: ['backup-status'] as const,
  collectorAudit: ['collector-audit'] as const,
  deliveries: ['deliveries'] as const,
  users: ['users'] as const,
  rbacMe: ['rbac', 'me'] as const,
  rbacRoles: ['rbac', 'roles'] as const,
  rbacRoleDetail: (role: string) => ['rbac', 'roles', role] as const,
  rbacPolicies: ['rbac', 'policies'] as const,
  rbacAssignments: ['rbac', 'assignments'] as const,
  rbacAudit: ['rbac', 'audit'] as const,
  walletRegistryWallets: ['wallet-registry', 'wallets'] as const,
  walletRegistryWallet: (walletId: string) => ['wallet-registry', 'wallets', walletId] as const,
  walletRegistryMerchantWallets: (projectId: string) =>
    ['projects', projectId, 'wallet-registry-wallets'] as const,
  walletRegistryMerchantWallet: (projectId: string, walletId: string) =>
    ['projects', projectId, 'wallet-registry-wallets', walletId] as const,
  fiatRegions: ['fiat-rails', 'regions'] as const,
  fiatRailInfo: (rail: string) => ['fiat-rails', 'info', rail] as const,
  fiatRailAccounts: (projectId: string) => ['fiat-rails', 'rail-accounts', projectId] as const,
  fiatInvoices: (projectId: string) => ['fiat-rails', 'invoices', projectId] as const,
  fiatInvoice: (projectId: string, invoiceId: string) => ['fiat-rails', 'invoices', projectId, invoiceId] as const,
  walletRegistryFeePulls: ['wallet-registry', 'fee-pulls'] as const,
  walletRegistryAudit: ['wallet-registry', 'audit'] as const,
  offrampConnection: (projectId: string) => ['projects', projectId, 'offramp-connection'] as const,
  offrampBalances: (projectId: string) => ['projects', projectId, 'offramp-balances'] as const,
  offrampJobs: (projectId: string) => ['projects', projectId, 'offramp-jobs'] as const,
  publicCheckout: (id: string) => ['public-checkout', id] as const,
  unifiedCheckout: (id: string) => ['unified-checkout', id] as const,
  configSurface: ['settings', 'config'] as const,
  secrets: (limit: number, offset: number, q: string) => ['secrets', limit, offset, q] as const,
  secretMetadata: (name: string) => ['secrets', name, 'metadata'] as const,
};
