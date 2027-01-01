// payments hooks. Split out of lib/api/hooks.ts (packet REG-SPLIT):
// one file per screen area; pages import hooks from the
// lib/api/hooks barrel, never from this file directly.

import { useQuery } from '@tanstack/react-query';
import { api } from '../client';
import { useInvalidatingPost } from './post-mutation';
import { queryKeys } from './query-keys';
import type { PaymentsResponse } from '../types';
import type { CreatePaymentRequest, CreatePaymentResponse } from '../types/payments';

export function usePayments() {
  return useQuery({
    queryKey: queryKeys.payments,
    queryFn: () => api.get<PaymentsResponse>('/api/payments'),
  });
}

// Invoice creation (packet F2): the create-invoice page's mutation.
// The retired page re-read the core lists after every money action
// (reloadCore / go("sweeps")); this mutation invalidates the same
// keys, so the visible result is the same fresh data. It lives here,
// with the payments read, because its route is POST /api/payments —
// the public payer checkout hooks in checkout.ts only read and
// choose on an already-created payment.
export function useCreatePayment() {
  return useInvalidatingPost<CreatePaymentRequest, CreatePaymentResponse>('/api/payments', [
    queryKeys.payments,
    queryKeys.projects,
    queryKeys.overview,
  ]);
}
