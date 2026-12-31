// rbac hooks. Split out of lib/api/hooks.ts (packet REG-SPLIT):
// one file per screen area; pages import hooks from the
// lib/api/hooks barrel, never from this file directly.

import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { api } from '../client';
import { queryKeys } from './query-keys';
import type { RbacAssignmentsResponse, RbacAuditResponse, RbacMeResponse, RbacPoliciesResponse, RbacRoleDetailResponse, RbacRolesResponse } from '../types';

export function useRbacMe() {
  return useQuery({
    queryKey: queryKeys.rbacMe,
    queryFn: () => api.get<RbacMeResponse>('/api/rbac/me'),
  });
}
export function useRbacRoles(enabled = true) {
  return useQuery({
    queryKey: queryKeys.rbacRoles,
    queryFn: () => api.get<RbacRolesResponse>('/api/rbac/roles'),
    enabled,
  });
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
  return useQuery({
    queryKey: queryKeys.rbacPolicies,
    queryFn: () => api.get<RbacPoliciesResponse>('/api/rbac/policies'),
    enabled,
  });
}
export function useRbacAssignments(enabled = true) {
  return useQuery({
    queryKey: queryKeys.rbacAssignments,
    queryFn: () => api.get<RbacAssignmentsResponse>('/api/rbac/assignments'),
    enabled,
  });
}
export function useRbacAudit(enabled = true) {
  return useQuery({
    queryKey: queryKeys.rbacAudit,
    queryFn: () => api.get<RbacAuditResponse>('/api/rbac/audit'),
    enabled,
  });
}
export function useGrantRbacPermission() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (vars: { role: string; resource: string; action: string }) =>
      api.post<{ granted: boolean; changed: boolean }>(
        '/api/rbac/roles/' + encodeURIComponent(vars.role) + '/permissions',
        { resource: vars.resource, action: vars.action },
      ),
    onSuccess: (_data, vars) => {
      void qc.invalidateQueries({ queryKey: queryKeys.rbacMe });
      void qc.invalidateQueries({ queryKey: queryKeys.rbacRoles });
      void qc.invalidateQueries({ queryKey: queryKeys.rbacRoleDetail(vars.role) });
      void qc.invalidateQueries({ queryKey: queryKeys.rbacPolicies });
      void qc.invalidateQueries({ queryKey: queryKeys.rbacAudit });
    },
  });
}
export function useRevokeRbacPermission() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (vars: { role: string; resource: string; action: string }) =>
      api.delete<{ revoked: boolean; changed: boolean }>(
        '/api/rbac/roles/' +
          encodeURIComponent(vars.role) +
          '/permissions?resource=' +
          encodeURIComponent(vars.resource) +
          '&action=' +
          encodeURIComponent(vars.action),
      ),
    onSuccess: (_data, vars) => {
      void qc.invalidateQueries({ queryKey: queryKeys.rbacMe });
      void qc.invalidateQueries({ queryKey: queryKeys.rbacRoles });
      void qc.invalidateQueries({ queryKey: queryKeys.rbacRoleDetail(vars.role) });
      void qc.invalidateQueries({ queryKey: queryKeys.rbacPolicies });
      void qc.invalidateQueries({ queryKey: queryKeys.rbacAudit });
    },
  });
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
      void qc.invalidateQueries({ queryKey: queryKeys.rbacAssignments });
      void qc.invalidateQueries({ queryKey: queryKeys.users });
      void qc.invalidateQueries({ queryKey: queryKeys.rbacAudit });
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
      void qc.invalidateQueries({ queryKey: queryKeys.rbacAssignments });
      void qc.invalidateQueries({ queryKey: queryKeys.rbacAudit });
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
      void qc.invalidateQueries({ queryKey: queryKeys.rbacAssignments });
      void qc.invalidateQueries({ queryKey: queryKeys.rbacAudit });
    },
  });
}
