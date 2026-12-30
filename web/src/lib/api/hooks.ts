import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { api } from './client';
import type {
  CloudStatusResponse,
  CreatePaymentRequest,
  CreatePaymentResponse,
  CreateProjectRequest,
  CreateProjectResponse,
  EscrowResponse,
  HealthResponse,
  LoginRequest,
  LoginResponse,
  OverviewResponse,
  PaymentsResponse,
  ProjectActionResponse,
  ProjectsResponse,
  SaveSweepSettingsRequest,
  SaveSweepSettingsResponse,
  SetupRequest,
  SetupResponse,
  SetupStatusResponse,
  SweepSettingsResponse,
  SweepsResponse,
  SweepTriggerResponse,
  WatcherStatusResponse,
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
