// session hooks. Split out of lib/api/hooks.ts (packet REG-SPLIT):
// one file per screen area; pages import hooks from the
// lib/api/hooks barrel, never from this file directly.

import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { api } from '../client';
import { queryKeys } from './query-keys';
import type { ChangePasswordRequest, LoginRequest, LoginResponse, MessageResponse, PasswordResetCompleteRequest, PasswordResetRequest, SetupRequest, SetupResponse, SetupStatusResponse, TotpDisableRequest, TotpSetupRequest, TotpSetupResponse, TotpVerifyRequest } from '../types';

// Auth hooks (packet F1): the boot probe, first-run setup, sign in and
// the one refresh exchange. The boot sequence mirrors the retired
// shell exactly: setup-status first; when it reports a presented
// refresh cookie and no session user, one POST /api/auth/refresh; the
// signed-in user always comes back from the server, never from
// browser storage.
export function useSetupStatus() {
  return useQuery({
    queryKey: queryKeys.setupStatus,
    queryFn: () => api.get<SetupStatusResponse>('/api/auth/setup-status'),
    retry: false,
  });
}
export function useRefreshSession() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: () => api.post<LoginResponse>('/api/auth/refresh'),
    onSettled: () => {
      void queryClient.invalidateQueries({ queryKey: queryKeys.setupStatus });
    },
  });
}
export function useLogin() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (body: LoginRequest) => api.post<LoginResponse>('/api/auth/login', body),
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: queryKeys.setupStatus });
      void queryClient.invalidateQueries({ queryKey: queryKeys.overview });
    },
  });
}
export function usePasswordResetRequest() {
  return useMutation({
    mutationFn: (body: PasswordResetRequest) =>
      api.post<MessageResponse>('/api/auth/password-reset/request', body),
  });
}
export function usePasswordResetComplete() {
  return useMutation({
    mutationFn: (body: PasswordResetCompleteRequest) =>
      api.post<MessageResponse>('/api/auth/password-reset/complete', body),
  });
}
export function useSetup() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (body: SetupRequest) => api.post<SetupResponse>('/api/auth/setup', body),
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: queryKeys.setupStatus });
      void queryClient.invalidateQueries({ queryKey: queryKeys.overview });
    },
  });
}
export function useChangePassword() {
  return useMutation({
    mutationFn: (body: ChangePasswordRequest) =>
      api.post<MessageResponse>('/api/auth/change-password', body),
  });
}
export function useTotpSetup() {
  return useMutation({
    mutationFn: (body: TotpSetupRequest) => api.post<TotpSetupResponse>('/api/auth/totp/setup', body),
  });
}
export function useTotpVerify() {
  return useMutation({
    mutationFn: (body: TotpVerifyRequest) => api.post('/api/auth/totp/verify', body),
  });
}
export function useTotpDisable() {
  return useMutation({
    mutationFn: (body: TotpDisableRequest) => api.post('/api/auth/totp/disable', body),
  });
}
