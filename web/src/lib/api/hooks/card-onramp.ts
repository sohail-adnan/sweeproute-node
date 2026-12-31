// card-onramp hooks. Split out of lib/api/hooks.ts (packet REG-SPLIT):
// one file per screen area; pages import hooks from the
// lib/api/hooks barrel, never from this file directly.

import { useMutation } from '@tanstack/react-query';
import { api } from '../client';
import type { CardOnrampSessionResponse } from '../types';

export function useCreateCardSession() {
  return useMutation({
    mutationFn: (id: string) =>
      api.post<CardOnrampSessionResponse>(
        '/api/checkout/unified/' + encodeURIComponent(id) + '/card-session',
        {},
      ),
  });
}
