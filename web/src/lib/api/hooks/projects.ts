// projects hooks. Split out of lib/api/hooks.ts (packet REG-SPLIT):
// one file per screen area; pages import hooks from the
// lib/api/hooks barrel, never from this file directly.

import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { api } from '../client';
import { queryKeys } from './query-keys';
import type { CreateProjectRequest, CreateProjectResponse, ProjectActionResponse, ProjectsResponse } from '../types';

export function useProjects() {
  return useQuery({
    queryKey: queryKeys.projects,
    queryFn: () => api.get<ProjectsResponse>('/api/projects'),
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
