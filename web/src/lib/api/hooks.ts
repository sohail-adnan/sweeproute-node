import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { isOfframpJobActive } from '../offramp';
import { api } from './client';
import type {
  AlertsResponse,
  BackupStatusResponse,
  CardOnrampSessionResponse,
  ChangePasswordRequest,
  ChooseUnifiedRailResponse,
  CloudStatusResponse,
  CollectorAuditResponse,
  CreatePaymentRequest,
  CreatePaymentResponse,
  CreateProjectRequest,
  CreateProjectResponse,
  CreateOfframpJobRequest,
  CreateOfframpJobResponse,
  DeliveriesResponse,
  EscrowResponse,
  HealthResponse,
  InviteUserRequest,
  LoginRequest,
  LoginResponse,
  MessageResponse,
  OfframpBalancesResponse,
  PasswordResetCompleteRequest,
  PasswordResetRequest,
  OfframpConnectionResponse,
  OfframpJobsResponse,
  OverviewResponse,
  PaymentsResponse,
  ProjectActionResponse,
  ProjectsResponse,
  PublicCheckoutResponse,
  PublicUnifiedCheckoutResponse,
  RbacAssignmentsResponse,
  RbacAuditResponse,
  RbacMeResponse,
  RbacPoliciesResponse,
  RbacRoleDetailResponse,
  RbacRolesResponse,
  RecordOfframpTransferResponse,
  RevealSecretRequest,
  RevealSecretResponse,
  RotateApiKeyResponse,
  SaveOfframpConnectionRequest,
  SaveSweepSettingsRequest,
  SaveSweepSettingsResponse,
  SecretEntrySummary,
  SecretsListResponse,
  SetupRequest,
  SetupResponse,
  SetupStatusResponse,
  SweepSettingsResponse,
  SweepsResponse,
  SweepTriggerResponse,
  TotpDisableRequest,
  TotpSetupRequest,
  TotpSetupResponse,
  TotpVerifyRequest,
  UpdateSecretRequest,
  UpdateSecretResponse,
  UpdateWebhookRequest,
  UpdateWebhookResponse,
  UsersResponse,
  VetoCollectorRequest,
  VetoCollectorResponse,
  WatcherStatusResponse,
  WhopSessionResponse,
} from './types';

// TanStack Query hooks — the only way pages read API data (DESIGN
// section 6). Query keys are centralised here; mutations belong here
// too, invalidating the affected keys, never hand-wired in pages.
export const queryKeys = {
  overview: ['overview'] as const,
  projects: ['projects'] as const,
  payments: ['payments'] as const,
  sweepSettings: (projectId: string) => ['projects', projectId, 'sweep-settings'] as const,
  cloudStatus: ['cloud-status'] as const,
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
  offrampConnection: (projectId: string) => ['projects', projectId, 'offramp-connection'] as const,
  offrampBalances: (projectId: string) => ['projects', projectId, 'offramp-balances'] as const,
  offrampJobs: (projectId: string) => ['projects', projectId, 'offramp-jobs'] as const,
  publicCheckout: (id: string) => ['public-checkout', id] as const,
  unifiedCheckout: (id: string) => ['unified-checkout', id] as const,
  secrets: (limit: number, offset: number, q: string) => ['secrets', limit, offset, q] as const,
  secretMetadata: (name: string) => ['secrets', name, 'metadata'] as const,
};

export function useOverview() {
  return useQuery({
    queryKey: queryKeys.overview,
    queryFn: () => api.get<OverviewResponse>('/api/overview'),
  });
}

export function useProjects() {
  return useQuery({
    queryKey: queryKeys.projects,
    queryFn: () => api.get<ProjectsResponse>('/api/projects'),
  });
}

export function usePayments() {
  return useQuery({
    queryKey: queryKeys.payments,
    queryFn: () => api.get<PaymentsResponse>('/api/payments'),
  });
}

export function useSweepSettings(projectId: string | undefined) {
  return useQuery({
    queryKey: queryKeys.sweepSettings(projectId ?? ''),
    queryFn: () =>
      api.get<SweepSettingsResponse>('/api/projects/' + encodeURIComponent(projectId ?? '') + '/sweep-settings'),
    enabled: Boolean(projectId),
  });
}

export function useCloudStatus() {
  return useQuery({
    queryKey: queryKeys.cloudStatus,
    queryFn: () => api.get<CloudStatusResponse>('/api/cloud/status'),
    retry: false,
  });
}

export function useHealth() {
  return useQuery({
    queryKey: queryKeys.health,
    queryFn: () => api.get<HealthResponse>('/health'),
    retry: false,
    refetchInterval: 30000,
  });
}

// Auth hooks (packet F1): the boot probe, first-run setup, sign in and
// the one refresh exchange. The boot sequence mirrors the retired
// shell exactly: setup-status first; when it reports a presented
// refresh cookie and no session user, one POST /api/auth/refresh; the
// signed-in user always comes back from the server, never from
// browser storage.
export function useSetupStatus() {
  return useQuery({
    queryKey: queryKeys.setupStatus,
    queryFn: () => api.get<SetupStatusResponse>('/api/auth/setup-status'),
    retry: false,
  });
}

export function useRefreshSession() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: () => api.post<LoginResponse>('/api/auth/refresh'),
    onSettled: () => {
      void queryClient.invalidateQueries({ queryKey: queryKeys.setupStatus });
    },
  });
}

export function useLogin() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (body: LoginRequest) => api.post<LoginResponse>('/api/auth/login', body),
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: queryKeys.setupStatus });
      void queryClient.invalidateQueries({ queryKey: queryKeys.overview });
    },
  });
}

export function usePasswordResetRequest() {
  return useMutation({
    mutationFn: (body: PasswordResetRequest) =>
      api.post<MessageResponse>('/api/auth/password-reset/request', body),
  });
}

export function usePasswordResetComplete() {
  return useMutation({
    mutationFn: (body: PasswordResetCompleteRequest) =>
      api.post<MessageResponse>('/api/auth/password-reset/complete', body),
  });
}

export function useSetup() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (body: SetupRequest) => api.post<SetupResponse>('/api/auth/setup', body),
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: queryKeys.setupStatus });
      void queryClient.invalidateQueries({ queryKey: queryKeys.overview });
    },
  });
}

// Money hooks (packet F2): invoice creation, sweep batches and their
// lifecycle actions, the chain watcher and the escrow rows. The
// retired pages re-read the core lists after every money action
// (reloadCore / go("sweeps")); the mutations here invalidate the same
// keys, so the visible result is the same fresh data.
export function useCreatePayment() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (body: CreatePaymentRequest) => api.post<CreatePaymentResponse>('/api/payments', body),
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: queryKeys.payments });
      void queryClient.invalidateQueries({ queryKey: queryKeys.projects });
      void queryClient.invalidateQueries({ queryKey: queryKeys.overview });
    },
  });
}

export function useSweeps() {
  return useQuery({
    queryKey: queryKeys.sweeps,
    queryFn: () => api.get<SweepsResponse>('/api/sweeps'),
  });
}

export function useTriggerSweep() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (chainId: number) => api.post<SweepTriggerResponse>('/api/sweeps/trigger', { chainId }),
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: queryKeys.sweeps });
    },
  });
}

function useSweepAction<TVars>(path: (vars: TVars) => string, body: (vars: TVars) => unknown) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (vars: TVars) => api.post(path(vars), body(vars)),
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: queryKeys.sweeps });
    },
  });
}

export function useMarkSweepSubmitted() {
  return useSweepAction<{ id: string; txHash: string }>(
    (v) => '/api/sweeps/' + encodeURIComponent(v.id) + '/submitted',
    (v) => ({ txHash: v.txHash }),
  );
}

export function useMarkSweepConfirmed() {
  return useSweepAction<{ id: string; txHash: string }>(
    (v) => '/api/sweeps/' + encodeURIComponent(v.id) + '/confirmed',
    (v) => ({ txHash: v.txHash }),
  );
}

export function useRequeueSweep() {
  return useSweepAction<{ id: string; reason: string }>(
    (v) => '/api/sweeps/' + encodeURIComponent(v.id) + '/requeue',
    (v) => ({ reason: v.reason }),
  );
}

export function useWatcherStatus() {
  return useQuery({
    queryKey: queryKeys.watcherStatus,
    queryFn: () => api.get<WatcherStatusResponse>('/api/watcher/status'),
  });
}

export function useEscrow() {
  return useQuery({
    queryKey: queryKeys.escrow,
    queryFn: () => api.get<EscrowResponse>('/api/escrow'),
  });
}

// Merchants and Projects hooks (packet F3): project creation, the
// remove / make-active actions and the sweep-settings save. The
// retired pages re-read the core lists after every action
// (reloadCore: overview, projects, payments); the mutations here
// invalidate the same keys, so the visible result is the same fresh
// data. The sweep-settings save re-reads that project's settings,
// exactly as the retired form re-ran its load() after saving.
export function useCreateProject() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (body: CreateProjectRequest) => api.post<CreateProjectResponse>('/api/projects', body),
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: queryKeys.projects });
      void queryClient.invalidateQueries({ queryKey: queryKeys.overview });
    },
  });
}

function useProjectAction(action: 'enable' | 'disable') {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (projectId: string) =>
      api.post<ProjectActionResponse>('/api/projects/' + encodeURIComponent(projectId) + '/' + action),
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: queryKeys.projects });
      void queryClient.invalidateQueries({ queryKey: queryKeys.payments });
      void queryClient.invalidateQueries({ queryKey: queryKeys.overview });
    },
  });
}

export function useEnableProject() {
  return useProjectAction('enable');
}

export function useDisableProject() {
  return useProjectAction('disable');
}

export function useSaveSweepSettings() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (vars: { projectId: string; body: SaveSweepSettingsRequest }) =>
      api.put<SaveSweepSettingsResponse>(
        '/api/projects/' + encodeURIComponent(vars.projectId) + '/sweep-settings',
        vars.body,
      ),
    onSuccess: (_res, vars) => {
      void queryClient.invalidateQueries({ queryKey: queryKeys.sweepSettings(vars.projectId) });
    },
  });
}

// Overview remainders, Connect and Admin hooks (packet F4): alerts,
// backup status, the cloud link's collector audit and veto, API-key
// rotation, the webhook save, webhook deliveries and their retry,
// the user list and invite, and the account security calls. The
// retired pages re-read their lists after every action (the
// deliveries retry re-rendered the page, the invite re-opened the
// users page, the webhook save re-ran reloadCore); the mutations
// here invalidate the same keys, so the visible result is the same
// fresh data.
export function useAlerts() {
  return useQuery({
    queryKey: queryKeys.alerts,
    queryFn: () => api.get<AlertsResponse>('/api/alerts'),
  });
}

export function useBackupStatus() {
  return useQuery({
    queryKey: queryKeys.backupStatus,
    queryFn: () => api.get<BackupStatusResponse>('/api/backup/status'),
  });
}

export function useCollectorAudit() {
  return useQuery({
    queryKey: queryKeys.collectorAudit,
    queryFn: () => api.get<CollectorAuditResponse>('/api/platform-collector/audit'),
    retry: false,
  });
}

export function useVetoCollector() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (body: VetoCollectorRequest) =>
      api.post<VetoCollectorResponse>('/api/platform-collector/veto', body),
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: queryKeys.collectorAudit });
    },
  });
}

export function useRotateApiKey() {
  return useMutation({
    mutationFn: (projectId: string) =>
      api.post<RotateApiKeyResponse>(
        '/api/projects/' + encodeURIComponent(projectId) + '/api-key/rotate',
      ),
  });
}

export function useUpdateWebhook() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (vars: { projectId: string; body: UpdateWebhookRequest }) =>
      api.put<UpdateWebhookResponse>(
        '/api/projects/' + encodeURIComponent(vars.projectId) + '/webhook',
        vars.body,
      ),
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: queryKeys.projects });
      void queryClient.invalidateQueries({ queryKey: queryKeys.overview });
    },
  });
}

export function useDeliveries() {
  return useQuery({
    queryKey: queryKeys.deliveries,
    queryFn: () => api.get<DeliveriesResponse>('/api/webhooks/deliveries'),
  });
}

export function useRetryDelivery() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (deliveryId: string) =>
      api.post('/api/webhooks/deliveries/' + encodeURIComponent(deliveryId) + '/retry'),
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: queryKeys.deliveries });
    },
  });
}

export function useUsers() {
  return useQuery({
    queryKey: queryKeys.users,
    queryFn: () => api.get<UsersResponse>('/api/users'),
    retry: false,
  });
}

export function useInviteUser() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (body: InviteUserRequest) => api.post('/api/users', body),
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: queryKeys.users });
    },
  });
}

export function useChangePassword() {
  return useMutation({
    mutationFn: (body: ChangePasswordRequest) =>
      api.post<MessageResponse>('/api/auth/change-password', body),
  });
}

export function useTotpSetup() {
  return useMutation({
    mutationFn: (body: TotpSetupRequest) => api.post<TotpSetupResponse>('/api/auth/totp/setup', body),
  });
}

export function useTotpVerify() {
  return useMutation({
    mutationFn: (body: TotpVerifyRequest) => api.post('/api/auth/totp/verify', body),
  });
}

export function useTotpDisable() {
  return useMutation({
    mutationFn: (body: TotpDisableRequest) => api.post('/api/auth/totp/disable', body),
  });
}

// Off-ramp hooks (packet F5): the exchange connection read and
// save, the pending-change approval pair, the contract-wallet
// balances, the conversion jobs and the transfer record. The
// retired pages re-ran their load() after every action — the
// connection save and the approval pair re-read the connection
// and the balances, a created job is read back by the Conversions
// page — so the mutations invalidate the same keys. The connection
// read keeps the retired contract: any failure (the API answers
// 404 when no connection exists) reads as "no connection yet" on
// the page, so the query itself never retries. The jobs read
// re-reads itself every 15 seconds while a conversion is running,
// exactly as the retired Conversions page refreshed itself; a job
// waiting for its signed transfer does not count as running.
export function useOfframpConnection(projectId: string | undefined) {
  return useQuery({
    queryKey: queryKeys.offrampConnection(projectId ?? ''),
    queryFn: () =>
      api.get<OfframpConnectionResponse>(
        '/api/projects/' + encodeURIComponent(projectId ?? '') + '/offramp/connection',
      ),
    enabled: Boolean(projectId),
    retry: false,
  });
}

export function useOfframpBalances(projectId: string | undefined) {
  return useQuery({
    queryKey: queryKeys.offrampBalances(projectId ?? ''),
    queryFn: () =>
      api.get<OfframpBalancesResponse>(
        '/api/projects/' + encodeURIComponent(projectId ?? '') + '/offramp/balances',
      ),
    enabled: Boolean(projectId),
  });
}

export function useOfframpJobs(projectId: string | undefined) {
  return useQuery({
    queryKey: queryKeys.offrampJobs(projectId ?? ''),
    queryFn: () =>
      api.get<OfframpJobsResponse>(
        '/api/projects/' + encodeURIComponent(projectId ?? '') + '/offramp/jobs',
      ),
    enabled: Boolean(projectId),
    refetchInterval: (query) =>
      (query.state.data?.jobs ?? []).some(isOfframpJobActive) ? 15000 : false,
  });
}

export function useSaveOfframpConnection() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (vars: { projectId: string; body: SaveOfframpConnectionRequest }) =>
      api.put<OfframpConnectionResponse>(
        '/api/projects/' + encodeURIComponent(vars.projectId) + '/offramp/connection',
        vars.body,
      ),
    onSuccess: (_res, vars) => {
      void queryClient.invalidateQueries({ queryKey: queryKeys.offrampConnection(vars.projectId) });
      void queryClient.invalidateQueries({ queryKey: queryKeys.offrampBalances(vars.projectId) });
    },
  });
}

function useOfframpChangeAction(actionPath: '/approve-change' | '/cancel-change') {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (projectId: string) =>
      api.post<OfframpConnectionResponse>(
        '/api/projects/' + encodeURIComponent(projectId) + '/offramp/connection' + actionPath,
      ),
    onSuccess: (_res, projectId) => {
      void queryClient.invalidateQueries({ queryKey: queryKeys.offrampConnection(projectId) });
      void queryClient.invalidateQueries({ queryKey: queryKeys.offrampBalances(projectId) });
    },
  });
}

export function useApproveOfframpChange() {
  return useOfframpChangeAction('/approve-change');
}

export function useCancelOfframpChange() {
  return useOfframpChangeAction('/cancel-change');
}

export function useCreateOfframpJob() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (vars: { projectId: string; body: CreateOfframpJobRequest }) =>
      api.post<CreateOfframpJobResponse>(
        '/api/projects/' + encodeURIComponent(vars.projectId) + '/offramp/jobs',
        vars.body,
      ),
    onSuccess: (_res, vars) => {
      void queryClient.invalidateQueries({ queryKey: queryKeys.offrampJobs(vars.projectId) });
    },
  });
}

export function useRecordOfframpTransfer() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (vars: { projectId: string; jobId: string; txHash: string }) =>
      api.post<RecordOfframpTransferResponse>(
        '/api/projects/' +
          encodeURIComponent(vars.projectId) +
          '/offramp/jobs/' +
          encodeURIComponent(vars.jobId) +
          '/transfer',
        { txHash: vars.txHash },
      ),
    onSuccess: (_res, vars) => {
      void queryClient.invalidateQueries({ queryKey: queryKeys.offrampJobs(vars.projectId) });
    },
  });
}

// Public payer checkout hooks (packet E1): no operator sign-in required.
export function useUnifiedCheckout(id: string | undefined) {
  return useQuery({
    queryKey: queryKeys.unifiedCheckout(id ?? ''),
    queryFn: () =>
      api.get<PublicUnifiedCheckoutResponse>('/api/checkout/unified/' + encodeURIComponent(id ?? '')),
    enabled: Boolean(id),
    retry: false,
    refetchInterval: (query) => {
      const status = query.state.data?.checkout.status;
      return status === 'open' ? 5000 : false;
    },
  });
}

export function usePublicCheckout(
  id: string | undefined,
  options?: { enabled?: boolean },
) {
  return useQuery({
    queryKey: queryKeys.publicCheckout(id ?? ''),
    queryFn: () =>
      api.get<PublicCheckoutResponse>('/api/checkout/' + encodeURIComponent(id ?? '')),
    enabled: Boolean(id) && (options?.enabled ?? true),
    retry: false,
    refetchInterval: (query) => {
      const st = String(query.state.data?.payment.status ?? '').toLowerCase();
      return ['pending', 'scanning', 'confirming', 'detected'].includes(st) ? 5000 : false;
    },
  });
}

export function useChooseUnifiedRail() {
  return useMutation({
    mutationFn: (vars: { id: string; rail: 'crypto' | 'fiat' }) =>
      api.post<ChooseUnifiedRailResponse>(
        '/api/checkout/unified/' + encodeURIComponent(vars.id) + '/choose',
        { rail: vars.rail },
      ),
  });
}

export function useCreateCardSession() {
  return useMutation({
    mutationFn: (id: string) =>
      api.post<CardOnrampSessionResponse>(
        '/api/checkout/unified/' + encodeURIComponent(id) + '/card-session',
        {},
      ),
  });
}

export function useCreateWhopSession() {
  return useMutation({
    mutationFn: (id: string) =>
      api.post<WhopSessionResponse>(
        '/api/checkout/unified/' + encodeURIComponent(id) + '/whop-session',
        {},
      ),
  });
}

export function useSecrets(limit = 25, offset = 0, q = '') {
  const params = new URLSearchParams({
    limit: String(limit),
    offset: String(offset),
  });
  if (q.trim()) params.set('q', q.trim());
  return useQuery({
    queryKey: queryKeys.secrets(limit, offset, q),
    queryFn: () => api.get<SecretsListResponse>(`/api/secrets?${params.toString()}`),
  });
}

export function useSecretMetadata(name: string | undefined) {
  return useQuery({
    queryKey: queryKeys.secretMetadata(name ?? ''),
    queryFn: () =>
      api.get<SecretEntrySummary>(`/api/secrets/${encodeURIComponent(name ?? '')}/metadata`),
    enabled: Boolean(name),
  });
}

export function useRevealSecret() {
  return useMutation({
    mutationFn: ({ name, totpCode }: RevealSecretRequest) =>
      api.post<RevealSecretResponse>(
        `/api/secrets/${encodeURIComponent(name)}/reveal`,
        { totpCode },
      ),
  });
}

export function useUpdateSecret() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: ({ name, value }: UpdateSecretRequest) =>
      api.put<UpdateSecretResponse>(
        `/api/secrets/${encodeURIComponent(name)}`,
        { value },
      ),
    onSuccess: () => {
      void qc.invalidateQueries({ queryKey: ['secrets'] });
    },
  });
}

export function useRbacMe() {
  return useQuery({
    queryKey: queryKeys.rbacMe,
    queryFn: () => api.get<RbacMeResponse>('/api/rbac/me'),
  });
}

export function useRbacRoles(enabled = true) {
  return useQuery({
    queryKey: queryKeys.rbacRoles,
    queryFn: () => api.get<RbacRolesResponse>('/api/rbac/roles'),
    enabled,
  });
}

export function useRbacRoleDetail(role: string | undefined, enabled = true) {
  return useQuery({
    queryKey: queryKeys.rbacRoleDetail(role ?? ''),
    queryFn: () =>
      api.get<RbacRoleDetailResponse>('/api/rbac/roles/' + encodeURIComponent(role ?? '')),
    enabled: Boolean(role) && enabled,
  });
}

export function useRbacPolicies(enabled = true) {
  return useQuery({
    queryKey: queryKeys.rbacPolicies,
    queryFn: () => api.get<RbacPoliciesResponse>('/api/rbac/policies'),
    enabled,
  });
}

export function useRbacAssignments(enabled = true) {
  return useQuery({
    queryKey: queryKeys.rbacAssignments,
    queryFn: () => api.get<RbacAssignmentsResponse>('/api/rbac/assignments'),
    enabled,
  });
}

export function useRbacAudit(enabled = true) {
  return useQuery({
    queryKey: queryKeys.rbacAudit,
    queryFn: () => api.get<RbacAuditResponse>('/api/rbac/audit'),
    enabled,
  });
}

export function useGrantRbacPermission() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (vars: { role: string; resource: string; action: string }) =>
      api.post<{ granted: boolean; changed: boolean }>(
        '/api/rbac/roles/' + encodeURIComponent(vars.role) + '/permissions',
        { resource: vars.resource, action: vars.action },
      ),
    onSuccess: (_data, vars) => {
      void qc.invalidateQueries({ queryKey: queryKeys.rbacMe });
      void qc.invalidateQueries({ queryKey: queryKeys.rbacRoles });
      void qc.invalidateQueries({ queryKey: queryKeys.rbacRoleDetail(vars.role) });
      void qc.invalidateQueries({ queryKey: queryKeys.rbacPolicies });
      void qc.invalidateQueries({ queryKey: queryKeys.rbacAudit });
    },
  });
}

export function useRevokeRbacPermission() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (vars: { role: string; resource: string; action: string }) =>
      api.delete<{ revoked: boolean; changed: boolean }>(
        '/api/rbac/roles/' +
          encodeURIComponent(vars.role) +
          '/permissions?resource=' +
          encodeURIComponent(vars.resource) +
          '&action=' +
          encodeURIComponent(vars.action),
      ),
    onSuccess: (_data, vars) => {
      void qc.invalidateQueries({ queryKey: queryKeys.rbacMe });
      void qc.invalidateQueries({ queryKey: queryKeys.rbacRoles });
      void qc.invalidateQueries({ queryKey: queryKeys.rbacRoleDetail(vars.role) });
      void qc.invalidateQueries({ queryKey: queryKeys.rbacPolicies });
      void qc.invalidateQueries({ queryKey: queryKeys.rbacAudit });
    },
  });
}

export function useAssignUserRole() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (vars: { userId: string; role: string }) =>
      api.put<{ updated: boolean }>(
        '/api/rbac/users/' + encodeURIComponent(vars.userId) + '/role',
        { role: vars.role },
      ),
    onSuccess: () => {
      void qc.invalidateQueries({ queryKey: queryKeys.rbacAssignments });
      void qc.invalidateQueries({ queryKey: queryKeys.users });
      void qc.invalidateQueries({ queryKey: queryKeys.rbacAudit });
    },
  });
}

export function useUpsertProjectMembership() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (vars: { userId: string; projectId: string; role: string }) =>
      api.put<{ saved: boolean }>(
        '/api/rbac/users/' + encodeURIComponent(vars.userId) + '/memberships',
        { projectId: vars.projectId, role: vars.role },
      ),
    onSuccess: () => {
      void qc.invalidateQueries({ queryKey: queryKeys.rbacAssignments });
      void qc.invalidateQueries({ queryKey: queryKeys.rbacAudit });
    },
  });
}

export function useRemoveProjectMembership() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (vars: { userId: string; projectId: string }) =>
      api.delete<{ removed: boolean }>(
        '/api/rbac/users/' +
          encodeURIComponent(vars.userId) +
          '/memberships/' +
          encodeURIComponent(vars.projectId),
      ),
    onSuccess: () => {
      void qc.invalidateQueries({ queryKey: queryKeys.rbacAssignments });
      void qc.invalidateQueries({ queryKey: queryKeys.rbacAudit });
    },
  });
}
