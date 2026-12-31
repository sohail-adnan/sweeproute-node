// sweeps hooks. Split out of lib/api/hooks.ts (packet REG-SPLIT):
// one file per screen area; pages import hooks from the
// lib/api/hooks barrel, never from this file directly.

import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { api } from '../client';
import { queryKeys } from './query-keys';
import type { EscrowResponse, SweepTriggerResponse, SweepsResponse, WatcherStatusResponse } from '../types';

export function useSweeps() {
  return useQuery({
    queryKey: queryKeys.sweeps,
    queryFn: () => api.get<SweepsResponse>('/api/sweeps'),
  });
}
export function useTriggerSweep() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (chainId: number) => api.post<SweepTriggerResponse>('/api/sweeps/trigger', { chainId }),
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: queryKeys.sweeps });
    },
  });
}
function useSweepAction<TVars>(path: (vars: TVars) => string, body: (vars: TVars) => unknown) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (vars: TVars) => api.post(path(vars), body(vars)),
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: queryKeys.sweeps });
    },
  });
}
export function useMarkSweepSubmitted() {
  return useSweepAction<{ id: string; txHash: string }>(
    (v) => '/api/sweeps/' + encodeURIComponent(v.id) + '/submitted',
    (v) => ({ txHash: v.txHash }),
  );
}
export function useMarkSweepConfirmed() {
  return useSweepAction<{ id: string; txHash: string }>(
    (v) => '/api/sweeps/' + encodeURIComponent(v.id) + '/confirmed',
    (v) => ({ txHash: v.txHash }),
  );
}
export function useRequeueSweep() {
  return useSweepAction<{ id: string; reason: string }>(
    (v) => '/api/sweeps/' + encodeURIComponent(v.id) + '/requeue',
    (v) => ({ reason: v.reason }),
  );
}
export function useWatcherStatus() {
  return useQuery({
    queryKey: queryKeys.watcherStatus,
    queryFn: () => api.get<WatcherStatusResponse>('/api/watcher/status'),
  });
}
export function useEscrow() {
  return useQuery({
    queryKey: queryKeys.escrow,
    queryFn: () => api.get<EscrowResponse>('/api/escrow'),
  });
}
