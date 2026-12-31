// secrets hooks. Split out of lib/api/hooks.ts (packet REG-SPLIT):
// one file per screen area; pages import hooks from the
// lib/api/hooks barrel, never from this file directly.

import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { api } from '../client';
import { queryKeys } from './query-keys';
import type { RevealSecretRequest, RevealSecretResponse, SecretEntrySummary, SecretsListResponse, UpdateSecretRequest, UpdateSecretResponse } from '../types';

export function useSecrets(limit = 25, offset = 0, q = '') {
  const params = new URLSearchParams({
    limit: String(limit),
    offset: String(offset),
  });
  if (q.trim()) params.set('q', q.trim());
  return useQuery({
    queryKey: queryKeys.secrets(limit, offset, q),
    queryFn: () => api.get<SecretsListResponse>(`/api/secrets?${params.toString()}`),
  });
}
export function useSecretMetadata(name: string | undefined) {
  return useQuery({
    queryKey: queryKeys.secretMetadata(name ?? ''),
    queryFn: () =>
      api.get<SecretEntrySummary>(`/api/secrets/${encodeURIComponent(name ?? '')}/metadata`),
    enabled: Boolean(name),
  });
}
export function useRevealSecret() {
  return useMutation({
    mutationFn: ({ name, totpCode }: RevealSecretRequest) =>
      api.post<RevealSecretResponse>(
        `/api/secrets/${encodeURIComponent(name)}/reveal`,
        { totpCode },
      ),
  });
}
export function useUpdateSecret() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: ({ name, value }: UpdateSecretRequest) =>
      api.put<UpdateSecretResponse>(
        `/api/secrets/${encodeURIComponent(name)}`,
        { value },
      ),
    onSuccess: () => {
      void qc.invalidateQueries({ queryKey: ['secrets'] });
    },
  });
}
