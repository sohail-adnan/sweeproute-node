// checkout hooks. Split out of lib/api/hooks.ts (packet REG-SPLIT):
// one file per screen area; pages import hooks from the
// lib/api/hooks barrel, never from this file directly.

import { useMutation, useQuery } from '@tanstack/react-query';
import { api } from '../client';
import { queryKeys } from './query-keys';
import type { ChooseUnifiedRailResponse, PublicCheckoutResponse, PublicUnifiedCheckoutResponse } from '../types';

// Public payer checkout hooks (packet E1): no operator sign-in required.
export function useUnifiedCheckout(id: string | undefined) {
  return useQuery({
    queryKey: queryKeys.unifiedCheckout(id ?? ''),
    queryFn: () =>
      api.get<PublicUnifiedCheckoutResponse>('/api/checkout/unified/' + encodeURIComponent(id ?? '')),
    enabled: Boolean(id),
    retry: false,
    refetchInterval: (query) => {
      const status = query.state.data?.checkout.status;
      return status === 'open' ? 5000 : false;
    },
  });
}
export function usePublicCheckout(
  id: string | undefined,
  options?: { enabled?: boolean },
) {
  return useQuery({
    queryKey: queryKeys.publicCheckout(id ?? ''),
    queryFn: () =>
      api.get<PublicCheckoutResponse>('/api/checkout/' + encodeURIComponent(id ?? '')),
    enabled: Boolean(id) && (options?.enabled ?? true),
    retry: false,
    refetchInterval: (query) => {
      const st = String(query.state.data?.payment.status ?? '').toLowerCase();
      return ['pending', 'scanning', 'confirming', 'detected'].includes(st) ? 5000 : false;
    },
  });
}
export function useChooseUnifiedRail() {
  return useMutation({
    mutationFn: (vars: { id: string; rail: 'crypto' | 'fiat' }) =>
      api.post<ChooseUnifiedRailResponse>(
        '/api/checkout/unified/' + encodeURIComponent(vars.id) + '/choose',
        { rail: vars.rail },
      ),
  });
}
