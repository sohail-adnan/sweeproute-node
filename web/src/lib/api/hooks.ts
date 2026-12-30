import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { api } from './client';
import type {
  CloudStatusResponse,
  HealthResponse,
  LoginRequest,
  LoginResponse,
  OverviewResponse,
  PaymentsResponse,
  ProjectsResponse,
  SetupRequest,
  SetupResponse,
  SetupStatusResponse,
  SweepSettingsResponse,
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
