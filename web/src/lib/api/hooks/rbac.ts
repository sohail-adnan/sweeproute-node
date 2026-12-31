// rbac hooks. Split out of lib/api/hooks.ts (packet REG-SPLIT):
// one file per screen area; pages import hooks from the
// lib/api/hooks barrel, never from this file directly.

import { useMutation, useQuery, useQueryClient, type QueryClient } from '@tanstack/react-query';
import { api } from '../client';
import { queryKeys } from './query-keys';
import type { RbacAssignmentsResponse, RbacAuditResponse, RbacMeResponse, RbacPoliciesResponse, RbacRoleDetailResponse, RbacRolesResponse } from '../types';

// Invalidate a set of query keys (Gate 6 fix: every mutation below
// repeated its invalidate lines verbatim).
function invalidateKeys(qc: QueryClient, keys: readonly (readonly string[])[]) {
  for (const queryKey of keys) {
    void qc.invalidateQueries({ queryKey });
  }
}

// The reads a permission grant or revoke invalidates.
function invalidateRbacPermissionQueries(qc: QueryClient, role: string) {
  invalidateKeys(qc, [
    queryKeys.rbacMe,
    queryKeys.rbacRoles,
    queryKeys.rbacRoleDetail(role),
    queryKeys.rbacPolicies,
    queryKeys.rbacAudit,
  ]);
}

// The plain rbac list reads all share one shape: a fixed key, a GET
// of a fixed path, and an enabled flag.
function useRbacListQuery<T>(queryKey: readonly string[], path: string, enabled = true) {
  return useQuery({
    queryKey,
    queryFn: () => api.get<T>(path),
    enabled,
  });
}

// A grant/revoke mutation: the call itself differs, the
// invalidation on success is the shared block above.
function useRbacPermissionMutation<T>(
  mutationFn: (vars: { role: string; resource: string; action: string }) => Promise<T>,
) {
  const qc = useQueryClient();
  return useMutation({
    mutationFn,
    onSuccess: (_data, vars) => {
      invalidateRbacPermissionQueries(qc, vars.role);
    },
  });
}

export function useRbacMe() {
  return useRbacListQuery<RbacMeResponse>(queryKeys.rbacMe, '/api/rbac/me');
}
export function useRbacRoles(enabled = true) {
  return useRbacListQuery<RbacRolesResponse>(queryKeys.rbacRoles, '/api/rbac/roles', enabled);
}
export function useRbacRoleDetail(role: string | undefined, enabled = true) {
  return useQuery({
    queryKey: queryKeys.rbacRoleDetail(role ?? ''),
    queryFn: () =>
      api.get<RbacRoleDetailResponse>('/api/rbac/roles/' + encodeURIComponent(role ?? '')),
    enabled: Boolean(role) && enabled,
  });
}
export function useRbacPolicies(enabled = true) {
  return useRbacListQuery<RbacPoliciesResponse>(queryKeys.rbacPolicies, '/api/rbac/policies', enabled);
}
export function useRbacAssignments(enabled = true) {
  return useRbacListQuery<RbacAssignmentsResponse>(
    queryKeys.rbacAssignments,
    '/api/rbac/assignments',
    enabled,
  );
}
export function useRbacAudit(enabled = true) {
  return useRbacListQuery<RbacAuditResponse>(queryKeys.rbacAudit, '/api/rbac/audit', enabled);
}
export function useGrantRbacPermission() {
  return useRbacPermissionMutation((vars: { role: string; resource: string; action: string }) =>
    api.post<{ granted: boolean; changed: boolean }>(
      '/api/rbac/roles/' + encodeURIComponent(vars.role) + '/permissions',
      { resource: vars.resource, action: vars.action },
    ),
  );
}
export function useRevokeRbacPermission() {
  return useRbacPermissionMutation((vars: { role: string; resource: string; action: string }) =>
    api.delete<{ revoked: boolean; changed: boolean }>(
      '/api/rbac/roles/' +
        encodeURIComponent(vars.role) +
        '/permissions?resource=' +
        encodeURIComponent(vars.resource) +
        '&action=' +
        encodeURIComponent(vars.action),
    ),
  );
}
export function useAssignUserRole() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (vars: { userId: string; role: string }) =>
      api.put<{ updated: boolean }>(
        '/api/rbac/users/' + encodeURIComponent(vars.userId) + '/role',
        { role: vars.role },
      ),
    onSuccess: () => {
      invalidateKeys(qc, [queryKeys.rbacAssignments, queryKeys.users, queryKeys.rbacAudit]);
    },
  });
}
export function useUpsertProjectMembership() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (vars: { userId: string; projectId: string; role: string }) =>
      api.put<{ saved: boolean }>(
        '/api/rbac/users/' + encodeURIComponent(vars.userId) + '/memberships',
        { projectId: vars.projectId, role: vars.role },
      ),
    onSuccess: () => {
      invalidateKeys(qc, [queryKeys.rbacAssignments, queryKeys.rbacAudit]);
    },
  });
}
export function useRemoveProjectMembership() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (vars: { userId: string; projectId: string }) =>
      api.delete<{ removed: boolean }>(
        '/api/rbac/users/' +
          encodeURIComponent(vars.userId) +
          '/memberships/' +
          encodeURIComponent(vars.projectId),
      ),
    onSuccess: () => {
      invalidateKeys(qc, [queryKeys.rbacAssignments, queryKeys.rbacAudit]);
    },
  });
}
