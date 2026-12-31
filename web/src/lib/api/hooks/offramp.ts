// offramp hooks. Split out of lib/api/hooks.ts (packet REG-SPLIT):
// one file per screen area; pages import hooks from the
// lib/api/hooks barrel, never from this file directly.

import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { api } from '../client';
import { isOfframpJobActive } from '../../offramp';
import { queryKeys } from './query-keys';
import type { CreateOfframpJobRequest, CreateOfframpJobResponse, OfframpBalancesResponse, OfframpConnectionResponse, OfframpJobsResponse, RecordOfframpTransferResponse, SaveOfframpConnectionRequest } from '../types';

// Off-ramp hooks (packet F5): the exchange connection read and
// save, the pending-change approval pair, the contract-wallet
// balances, the conversion jobs and the transfer record. The
// retired pages re-ran their load() after every action — the
// connection save and the approval pair re-read the connection
// and the balances, a created job is read back by the Conversions
// page — so the mutations invalidate the same keys. The connection
// read keeps the retired contract: any failure (the API answers
// 404 when no connection exists) reads as "no connection yet" on
// the page, so the query itself never retries. The jobs read
// re-reads itself every 15 seconds while a conversion is running,
// exactly as the retired Conversions page refreshed itself; a job
// waiting for its signed transfer does not count as running.
export function useOfframpConnection(projectId: string | undefined) {
  return useQuery({
    queryKey: queryKeys.offrampConnection(projectId ?? ''),
    queryFn: () =>
      api.get<OfframpConnectionResponse>(
        '/api/projects/' + encodeURIComponent(projectId ?? '') + '/offramp/connection',
      ),
    enabled: Boolean(projectId),
    retry: false,
  });
}
export function useOfframpBalances(projectId: string | undefined) {
  return useQuery({
    queryKey: queryKeys.offrampBalances(projectId ?? ''),
    queryFn: () =>
      api.get<OfframpBalancesResponse>(
        '/api/projects/' + encodeURIComponent(projectId ?? '') + '/offramp/balances',
      ),
    enabled: Boolean(projectId),
  });
}
export function useOfframpJobs(projectId: string | undefined) {
  return useQuery({
    queryKey: queryKeys.offrampJobs(projectId ?? ''),
    queryFn: () =>
      api.get<OfframpJobsResponse>(
        '/api/projects/' + encodeURIComponent(projectId ?? '') + '/offramp/jobs',
      ),
    enabled: Boolean(projectId),
    refetchInterval: (query) =>
      (query.state.data?.jobs ?? []).some(isOfframpJobActive) ? 15000 : false,
  });
}
export function useSaveOfframpConnection() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (vars: { projectId: string; body: SaveOfframpConnectionRequest }) =>
      api.put<OfframpConnectionResponse>(
        '/api/projects/' + encodeURIComponent(vars.projectId) + '/offramp/connection',
        vars.body,
      ),
    onSuccess: (_res, vars) => {
      void queryClient.invalidateQueries({ queryKey: queryKeys.offrampConnection(vars.projectId) });
      void queryClient.invalidateQueries({ queryKey: queryKeys.offrampBalances(vars.projectId) });
    },
  });
}
function useOfframpChangeAction(actionPath: '/approve-change' | '/cancel-change') {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (projectId: string) =>
      api.post<OfframpConnectionResponse>(
        '/api/projects/' + encodeURIComponent(projectId) + '/offramp/connection' + actionPath,
      ),
    onSuccess: (_res, projectId) => {
      void queryClient.invalidateQueries({ queryKey: queryKeys.offrampConnection(projectId) });
      void queryClient.invalidateQueries({ queryKey: queryKeys.offrampBalances(projectId) });
    },
  });
}
export function useApproveOfframpChange() {
  return useOfframpChangeAction('/approve-change');
}
export function useCancelOfframpChange() {
  return useOfframpChangeAction('/cancel-change');
}
export function useCreateOfframpJob() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (vars: { projectId: string; body: CreateOfframpJobRequest }) =>
      api.post<CreateOfframpJobResponse>(
        '/api/projects/' + encodeURIComponent(vars.projectId) + '/offramp/jobs',
        vars.body,
      ),
    onSuccess: (_res, vars) => {
      void queryClient.invalidateQueries({ queryKey: queryKeys.offrampJobs(vars.projectId) });
    },
  });
}
export function useRecordOfframpTransfer() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (vars: { projectId: string; jobId: string; txHash: string }) =>
      api.post<RecordOfframpTransferResponse>(
        '/api/projects/' +
          encodeURIComponent(vars.projectId) +
          '/offramp/jobs/' +
          encodeURIComponent(vars.jobId) +
          '/transfer',
        { txHash: vars.txHash },
      ),
    onSuccess: (_res, vars) => {
      void queryClient.invalidateQueries({ queryKey: queryKeys.offrampJobs(vars.projectId) });
    },
  });
}
