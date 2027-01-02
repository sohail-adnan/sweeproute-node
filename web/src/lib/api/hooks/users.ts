// users hooks. Split out of lib/api/hooks.ts (packet REG-SPLIT):
// one file per screen area; pages import hooks from the
// lib/api/hooks barrel, never from this file directly.

import { useMutation, useQueryClient } from '@tanstack/react-query';
import { api } from '../client';
import { useGetQuery } from './get-query';
import { queryKeys } from './query-keys';
import type { InviteUserRequest, OperatorPasswordResetResponse, UsersResponse } from '../types';

export function useUsers() {
  return useGetQuery<UsersResponse>(queryKeys.users, '/api/users');
}
export function useOperatorPasswordReset() {
  return useMutation({
    mutationFn: (userId: string) =>
      api.post<OperatorPasswordResetResponse>(`/api/users/${userId}/password-reset`, {}),
  });
}
export function useInviteUser() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (body: InviteUserRequest) => api.post('/api/users', body),
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: queryKeys.users });
    },
  });
}
