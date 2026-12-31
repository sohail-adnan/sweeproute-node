// alerts hooks. Split out of lib/api/hooks.ts (packet REG-SPLIT):
// one file per screen area; pages import hooks from the
// lib/api/hooks barrel, never from this file directly.

import { useQuery } from '@tanstack/react-query';
import { api } from '../client';
import { queryKeys } from './query-keys';
import type { AlertsResponse } from '../types';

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
