// overview hooks. Split out of lib/api/hooks.ts (packet REG-SPLIT):
// one file per screen area; pages import hooks from the
// lib/api/hooks barrel, never from this file directly.

import { useQuery } from '@tanstack/react-query';
import { edition } from '../../../editions';
import { api } from '../client';
import { queryKeys } from './query-keys';
import type { AnalyticsRange, AnalyticsTotalsResponse, OverviewResponse } from '../types';

/** N-UI1 analytics totals (GET /api/analytics/totals): the
 *  caller's tenant only, optionally narrowed to one project. The
 *  range is a view control passed per request; nothing is stored. */
export function useAnalyticsTotals(range: AnalyticsRange, projectId?: string) {
  return useQuery({
    queryKey: queryKeys.analyticsTotals(range, projectId),
    queryFn: () =>
      api.get<AnalyticsTotalsResponse>(
        '/api/analytics/totals?range=' +
          encodeURIComponent(range) +
          (projectId ? '&projectId=' + encodeURIComponent(projectId) : ''),
      ),
    enabled: edition.name === 'node',
  });
}

export function useOverview() {
  return useQuery({
    queryKey: queryKeys.overview,
    queryFn: () => api.get<OverviewResponse>('/api/overview'),
    // C-AUTH Part 2 (cloud issue 246): /api/overview is node
    // vocabulary of the same kind as /api/cloud/status — the shared
    // shell reads it for the signed-in user, but the cloud Worker
    // does not serve it (it fell through to the API-token gate and
    // answered 401). The cloud edition never fires it; the shell
    // falls back to its plain signed-in label there. Node edition
    // behaviour is unchanged.
    enabled: edition.name === 'node',
  });
}
