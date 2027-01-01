// cloud hooks. Split out of lib/api/hooks.ts (packet REG-SPLIT):
// one file per screen area; pages import hooks from the
// lib/api/hooks barrel, never from this file directly.

import { useMutation, useQuery, useQueryClient, type QueryKey } from '@tanstack/react-query';
import { api } from '../client';
import { useGetQuery } from './get-query';
import { usePostMutation } from './post-mutation';
import { queryKeys } from './query-keys';
import type {
  ClearRegionSwitchRequest,
  ClearRegionSwitchResponse,
  CloudStatusResponse,
  CredentialHealthResponse,
  CreateOperatorRequest,
  OperatorListResponse,
  OperatorRecord,
  RegionSwitchesResponse,
  SetRegionSwitchRequest,
  SetRegionSwitchResponse,
} from '../types';
import type {
  AuditLogResponse,
  AuditSearchResponse,
  IssueOperatorKeyRequest,
  IssueOperatorKeyResponse,
  OperatorKeysResponse,
  RevokeOperatorKeyRequest,
  RevokeOperatorKeyResponse,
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

// Story C1 — the deployed Worker exposes a paginated collection and
// create route, but no GET-by-id route. Read every collection page so
// both the list and the detail screen use only served operator data.
export function useOperators() {
  return useQuery({
    queryKey: queryKeys.cloudOperators,
    queryFn: async () => {
      const operators: OperatorRecord[] = [];
      let cursor: string | null = null;
      do {
        const params = new URLSearchParams({ limit: '500' });
        if (cursor) params.set('cursor', cursor);
        const page = await api.get<OperatorListResponse>(`/admin/operators?${params.toString()}`);
        operators.push(...page.operators);
        cursor = page.nextCursor;
      } while (cursor);
      return { operators };
    },
    retry: false,
  });
}

export function useCreateOperator() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (body: CreateOperatorRequest) =>
      api.post<OperatorRecord>('/admin/operators', body),
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: queryKeys.cloudOperators });
    },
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

/** One cloud write (Gate 6 fix round for story C3, generalised by
 *  story C2): every cloud write hook differs only in the write
 *  itself and in the read it invalidates once the cloud answers —
 *  the region switches re-read that operator's switches, the
 *  scoped-key writes re-read the key list. */
function useCloudWrite<Req, Res>(write: (body: Req) => Promise<Res>, invalidatedKey: (vars: Req) => QueryKey) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: write,
    onSuccess: (_res, vars) => {
      void queryClient.invalidateQueries({ queryKey: invalidatedKey(vars) });
    },
  });
}

export function useSetRegionSwitch() {
  return useCloudWrite(
    (body: SetRegionSwitchRequest) => api.put<SetRegionSwitchResponse>('/admin/region-switches', body),
    (vars) => queryKeys.regionSwitches(vars.operatorId),
  );
}

export function useClearRegionSwitch() {
  return useCloudWrite(
    (body: ClearRegionSwitchRequest) => api.delete<ClearRegionSwitchResponse>('/admin/region-switches', body),
    (vars) => queryKeys.regionSwitches(vars.operatorId),
  );
}

export function usePublishSignedConfig() {
  return usePostMutation<SignedConfigPublishRequest, SignedConfigPublishResponse>('/admin/signed-config');
}

export function useRevokeLicence() {
  return usePostMutation<RevokeLicenceRequest, RevokeLicenceResponse>('/admin/licence/revoke');
}

// Story C2 — scoped keys. The list read and the two writes bind
// the deployed cloud Worker's operator-key routes directly, the
// same way the C3 hooks above bind theirs: GET lists key metadata
// only (the Worker serves no hash and no secret on the read), POST
// issues and returns the secret material exactly once, and DELETE
// revokes by key id with the body the Worker reads. Both writes
// re-read the key list once the cloud answers, through the one
// shared write factory the region switches use.

export function useOperatorKeys() {
  return useGetQuery<OperatorKeysResponse>(queryKeys.operatorKeys, '/admin/operators/keys');
}

export function useIssueOperatorKey() {
  return useCloudWrite(
    (body: IssueOperatorKeyRequest) => api.post<IssueOperatorKeyResponse>('/admin/operators/keys', body),
    () => queryKeys.operatorKeys,
  );
}

export function useRevokeOperatorKey() {
  return useCloudWrite(
    (body: RevokeOperatorKeyRequest) => api.delete<RevokeOperatorKeyResponse>('/admin/operators/keys', body),
    () => queryKeys.operatorKeys,
  );
}

// Story C6 — secret status. One read of the cloud's credential
// health route (the route the cloud login already proves the admin
// token against): names and health state per operator, nothing
// else. There is no write on this screen; the platform secret
// store is write-only and rotation happens outside it.
export function useCredentialHealth() {
  return useGetQuery<CredentialHealthResponse>(queryKeys.credentialHealth, '/admin/credential-health');
}

// Story C5 — audit log. The list read follows the Worker's cursor
// paging exactly: no cursor for the first page, the answered
// nextCursor for each following page, and the Worker's own clamp
// bounds the page size (the screen asks for 100). The search read
// is wired to the U3 search port's route shape
// (GET /admin/search?q=…); until that route lands in the deployed
// Worker the read fails with the Worker's own error, which the
// screen shows — it never falls back to filtering loaded rows.
export function useAuditLog(cursor: string | null, limit: number) {
  const path = '/admin/audit-log?limit=' + limit + (cursor ? '&cursor=' + encodeURIComponent(cursor) : '');
  return useGetQuery<AuditLogResponse>(queryKeys.auditLog(cursor), path);
}

export function useAuditSearch(query: string) {
  return useGetQuery<AuditSearchResponse>(
    queryKeys.auditSearch(query),
    '/admin/search?q=' + encodeURIComponent(query),
    query.trim().length > 0,
  );
}
