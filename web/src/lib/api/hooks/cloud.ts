// cloud hooks. Split out of lib/api/hooks.ts (packet REG-SPLIT):
// one file per screen area; pages import hooks from the
// lib/api/hooks barrel, never from this file directly.

import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { api } from '../client';
import { useGetQuery } from './get-query';
import { usePostMutation } from './post-mutation';
import { queryKeys } from './query-keys';
import type {
  ClearRegionSwitchRequest,
  ClearRegionSwitchResponse,
  CloudStatusResponse,
  CredentialHealthResponse,
  RegionSwitchesResponse,
  SetRegionSwitchRequest,
  SetRegionSwitchResponse,
} from '../types';
import type {
  RevokeLicenceRequest,
  RevokeLicenceResponse,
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

/** One region-switch write (Gate 6 fix round for story C3): the set
 *  and the clear differ only in the write itself; both re-read the
 *  operator's switches once the cloud answers. */
function useRegionSwitchWrite<Req extends { operatorId: string }, Res>(write: (body: Req) => Promise<Res>) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: write,
    onSuccess: (_res, vars) => {
      void queryClient.invalidateQueries({ queryKey: queryKeys.regionSwitches(vars.operatorId) });
    },
  });
}

export function useSetRegionSwitch() {
  return useRegionSwitchWrite((body: SetRegionSwitchRequest) =>
    api.put<SetRegionSwitchResponse>('/admin/region-switches', body),
  );
}

export function useClearRegionSwitch() {
  return useRegionSwitchWrite((body: ClearRegionSwitchRequest) =>
    api.delete<ClearRegionSwitchResponse>('/admin/region-switches', body),
  );
}

export function usePublishSignedConfig() {
  return usePostMutation<SignedConfigPublishRequest, SignedConfigPublishResponse>('/admin/signed-config');
}

export function useRevokeLicence() {
  return usePostMutation<RevokeLicenceRequest, RevokeLicenceResponse>('/admin/licence/revoke');
}

// Story C6 — secret status. One read of the cloud's credential
// health route (the route the cloud login already proves the admin
// token against): names and health state per operator, nothing
// else. There is no write on this screen; the platform secret
// store is write-only and rotation happens outside it.
export function useCredentialHealth() {
  return useGetQuery<CredentialHealthResponse>(queryKeys.credentialHealth, '/admin/credential-health');
}
