import { useQuery } from '@tanstack/react-query';
import { api } from './client';
import type {
  CloudStatusResponse,
  HealthResponse,
  OverviewResponse,
  PaymentsResponse,
  ProjectsResponse,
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
