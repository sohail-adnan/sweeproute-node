// collector hooks. Split out of lib/api/hooks.ts (packet REG-SPLIT):
// one file per screen area; pages import hooks from the
// lib/api/hooks barrel, never from this file directly.

import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { api } from '../client';
import { queryKeys } from './query-keys';
import type { CollectorAuditResponse, VetoCollectorRequest, VetoCollectorResponse } from '../types';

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
