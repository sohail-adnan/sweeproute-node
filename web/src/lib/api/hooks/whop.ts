// whop hooks. Split out of lib/api/hooks.ts (packet REG-SPLIT):
// one file per screen area; pages import hooks from the
// lib/api/hooks barrel, never from this file directly.

import { useMutation } from '@tanstack/react-query';
import { api } from '../client';
import type { WhopSessionResponse } from '../types';

export function useCreateWhopSession() {
  return useMutation({
    mutationFn: (id: string) =>
      api.post<WhopSessionResponse>(
        '/api/checkout/unified/' + encodeURIComponent(id) + '/whop-session',
        {},
      ),
  });
}
