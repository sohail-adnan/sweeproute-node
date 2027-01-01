// collector hooks. Split out of lib/api/hooks.ts (packet REG-SPLIT):
// one file per screen area; pages import hooks from the
// lib/api/hooks barrel, never from this file directly.

import { useQuery } from '@tanstack/react-query';
import { api } from '../client';
import { useInvalidatingPost } from './post-mutation';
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
  return useInvalidatingPost<VetoCollectorRequest, VetoCollectorResponse>('/api/platform-collector/veto', [
    queryKeys.collectorAudit,
  ]);
}
