// Foundation payouts hooks (packet E8). Split out of
// lib/api/hooks.ts (packet REG-SPLIT): one file per screen area;
// pages import hooks from the lib/api/hooks barrel, never from
// this file directly.

import { useMutation, useQueryClient } from '@tanstack/react-query';
import { api } from '../client';
import { useGetQuery } from './get-query';
import { queryKeys } from './query-keys';
import type {
  ApprovePayoutRequest,
  CreatePayoutRequest,
  IssuePayoutOtpResponse,
  Payout,
  PayoutListResponse,
  PayoutProjectRequest,
} from '../types';

export const payoutsPath = '/api/payouts';

export function listPayoutsPath(projectId: string): string {
  return `/api/payouts?projectId=${encodeURIComponent(projectId)}`;
}

export function payoutDetailPath(id: string, projectId: string): string {
  return `/api/payouts/${encodeURIComponent(id)}?projectId=${encodeURIComponent(projectId)}`;
}

export function payoutActionPath(id: string, action: 'otp' | 'approve' | 'submit'): string {
  const encoded = encodeURIComponent(id);
  if (action === 'otp') return `/api/payouts/${encoded}/otp`;
  if (action === 'approve') return `/api/payouts/${encoded}/approve`;
  return `/api/payouts/${encoded}/submit`;
}

export function usePayouts(projectId: string | undefined, enabled = true) {
  return useGetQuery<PayoutListResponse>(
    queryKeys.payouts(projectId ?? ''),
    listPayoutsPath(projectId ?? ''),
    enabled && Boolean(projectId),
  );
}

export function usePayout(id: string, projectId: string | undefined, enabled = true) {
  return useGetQuery<Payout>(
    queryKeys.payout(projectId ?? '', id),
    payoutDetailPath(id, projectId ?? ''),
    enabled && Boolean(id) && Boolean(projectId),
  );
}

export function useCreatePayout() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (body: CreatePayoutRequest) => api.post<Payout>(payoutsPath, body),
    onSuccess: (created) => {
      void queryClient.invalidateQueries({ queryKey: queryKeys.payouts(created.projectId) });
    },
  });
}

function usePayoutActionMutation<Req, Res>(
  id: string,
  action: 'otp' | 'approve' | 'submit',
  invalidatePayout = false,
) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (body: Req) => api.post<Res>(payoutActionPath(id, action), body),
    onSuccess: (res) => {
      if (!invalidatePayout) return;
      const payout = res as unknown as Payout;
      if (payout?.projectId && payout?.id) {
        void queryClient.invalidateQueries({ queryKey: queryKeys.payout(payout.projectId, payout.id) });
        void queryClient.invalidateQueries({ queryKey: queryKeys.payouts(payout.projectId) });
      }
    },
  });
}

export function useIssuePayoutOtp(id: string) {
  return usePayoutActionMutation<PayoutProjectRequest, IssuePayoutOtpResponse>(id, 'otp');
}

export function useApprovePayout(id: string) {
  return usePayoutActionMutation<ApprovePayoutRequest, Payout>(id, 'approve', true);
}

export function useSubmitPayout(id: string) {
  return usePayoutActionMutation<PayoutProjectRequest, Payout>(id, 'submit', true);
}
