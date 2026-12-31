// sweep-settings hooks. Split out of lib/api/hooks.ts (packet REG-SPLIT):
// one file per screen area; pages import hooks from the
// lib/api/hooks barrel, never from this file directly.

import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { api } from '../client';
import { queryKeys } from './query-keys';
import type { SaveSweepSettingsRequest, SaveSweepSettingsResponse, SweepSettingsResponse } from '../types';

export function useSweepSettings(projectId: string | undefined) {
  return useQuery({
    queryKey: queryKeys.sweepSettings(projectId ?? ''),
    queryFn: () =>
      api.get<SweepSettingsResponse>('/api/projects/' + encodeURIComponent(projectId ?? '') + '/sweep-settings'),
    enabled: Boolean(projectId),
  });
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
