// cloud hooks. Split out of lib/api/hooks.ts (packet REG-SPLIT):
// one file per screen area; pages import hooks from the
// lib/api/hooks barrel, never from this file directly.

import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { api } from '../client';
import { queryKeys } from './query-keys';
import type {
  ClearRegionSwitchRequest,
  ClearRegionSwitchResponse,
  CloudStatusResponse,
  RegionSwitchesResponse,
  RevokeLicenceRequest,
  RevokeLicenceResponse,
  SetRegionSwitchRequest,
  SetRegionSwitchResponse,
  SignedConfigPublishRequest,
  SignedConfigPublishResponse,
} from '../types';

export function useCloudStatus() {
  return useQuery({
    queryKey: queryKeys.cloudStatus,
    queryFn: () => api.get<CloudStatusResponse>('/api/cloud/status'),
    retry: false,
  });
}

// Story C3 — the cloud edition's operator-control hooks. These call
// the deployed cloud Worker's admin routes directly (the same shape
// the cloud login's credential check uses): the shared client
// attaches the in-memory cloud admin token, and a 401 ends the cloud
// session. The routes are the ones MCP-C2 ported into the Worker
// (admin_control.rs); no hook here names a route that file does not
// register.

export function useRegionSwitches(operatorId: string) {
  return useQuery({
    queryKey: queryKeys.regionSwitches(operatorId),
    queryFn: () =>
      api.get<RegionSwitchesResponse>(
        '/admin/region-switches?operatorId=' + encodeURIComponent(operatorId),
      ),
    enabled: operatorId.trim().length > 0,
    retry: false,
  });
}

export function useSetRegionSwitch() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (body: SetRegionSwitchRequest) =>
      api.put<SetRegionSwitchResponse>('/admin/region-switches', body),
    onSuccess: (_res, vars) => {
      void queryClient.invalidateQueries({ queryKey: queryKeys.regionSwitches(vars.operatorId) });
    },
  });
}

export function useClearRegionSwitch() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (body: ClearRegionSwitchRequest) =>
      api.delete<ClearRegionSwitchResponse>('/admin/region-switches', body),
    onSuccess: (_res, vars) => {
      void queryClient.invalidateQueries({ queryKey: queryKeys.regionSwitches(vars.operatorId) });
    },
  });
}

export function usePublishSignedConfig() {
  return useMutation({
    mutationFn: (body: SignedConfigPublishRequest) =>
      api.post<SignedConfigPublishResponse>('/admin/signed-config', body),
  });
}

export function useRevokeLicence() {
  return useMutation({
    mutationFn: (body: RevokeLicenceRequest) =>
      api.post<RevokeLicenceResponse>('/admin/licence/revoke', body),
  });
}
