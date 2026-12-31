// payments hooks. Split out of lib/api/hooks.ts (packet REG-SPLIT):
// one file per screen area; pages import hooks from the
// lib/api/hooks barrel, never from this file directly.

import { useQuery } from '@tanstack/react-query';
import { api } from '../client';
import { queryKeys } from './query-keys';
import type { PaymentsResponse } from '../types';

export function usePayments() {
  return useQuery({
    queryKey: queryKeys.payments,
    queryFn: () => api.get<PaymentsResponse>('/api/payments'),
  });
}
