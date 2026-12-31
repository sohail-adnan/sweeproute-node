// API types for the rbac area. Split out of lib/api/types.ts
// (packet REG-SPLIT): pages and hooks import every type from the
// lib/api/types barrel, never from this file directly.

import type { UserSummary } from './users';

export interface RbacPermission {
  resource: string;
  action: string;
}
export interface RbacMeResponse {
  role: string;
  permissions: RbacPermission[];
}
export interface RbacRoleSummary {
  id: string;
  label: string;
  scope: 'tenant' | 'project';
  description: string;
  grantedCount: number;
}
export interface RbacRolesResponse {
  roles: RbacRoleSummary[];
}
export interface RbacRoleDetailResponse {
  role: Omit<RbacRoleSummary, 'grantedCount'>;
  granted: RbacPermission[];
  available: RbacPermission[];
}
export interface RbacPolicyTuple {
  scope: string;
  role: string;
  domain: string;
  resource: string;
  action: string;
}
export interface RbacPoliciesResponse {
  policies: RbacPolicyTuple[];
}
export interface RbacMembership {
  userId: string;
  projectId: string;
  projectName: string;
  role: string;
}
export interface RbacAssignmentProject {
  id: string;
  name: string;
}
export interface RbacAssignmentsResponse {
  users: UserSummary[];
  memberships: RbacMembership[];
  projects: RbacAssignmentProject[];
}
export interface RbacAuditEvent {
  id: number | string;
  userId?: string | null;
  action: string;
  details: Record<string, unknown>;
  createdAt: string;
}
export interface RbacAuditResponse {
  events: RbacAuditEvent[];
}
