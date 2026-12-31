import { useEffect, useMemo, useState, type FormEvent } from 'react';
import { Badge } from '../components/ui/badge';
import { Button } from '../components/ui/button';
import { DataTable, type DataColumn } from '../components/ui/data-table';
import { EmptyState } from '../components/ui/empty-state';
import { ErrorNote } from '../components/ui/error-note';
import { FormField, Select } from '../components/ui/form-field';
import { LedgerRow } from '../components/ui/ledger-row';
import { Panel } from '../components/ui/panel';
import { pageById } from '../config/nav';
import { fill, text } from '../config/text';
import { SettingsPage } from '../layouts/settings-page';
import {
  useAssignUserRole,
  useGrantRbacPermission,
  useRbacAssignments,
  useRbacAudit,
  useRbacMe,
  useRbacPolicies,
  useRbacRoleDetail,
  useRbacRoles,
  useRemoveProjectMembership,
  useRevokeRbacPermission,
  useUpsertProjectMembership,
} from '../lib/api/hooks';
import type { RbacPermission, RbacPolicyTuple } from '../lib/api/types';

function hasPermission(permissions: RbacPermission[], resource: string, action: string): boolean {
  return permissions.some((p) => p.resource === resource && p.action === action);
}

const TENANT_AND_PROJECT_ROLES = ['root', 'operator_admin', 'merchant_admin', 'project_lead', 'viewer'] as const;
const PROJECT_ROLES = ['merchant_admin', 'project_lead', 'viewer'] as const;

export function PermissionsPage() {
  const page = pageById('permissions');
  const t = text.admin.permissions;
  const roleLabels = text.admin.roleLabels;

  const meQ = useRbacMe();
  const callerPerms = meQ.data?.permissions ?? [];
  const canReadPolicy = hasPermission(callerPerms, 'policy', 'read');
  const canUpdatePolicy = hasPermission(callerPerms, 'policy', 'update');
  const canReadUsers = hasPermission(callerPerms, 'user', 'read');
  const canUpdateUsers = hasPermission(callerPerms, 'user', 'update');

  const rolesQ = useRbacRoles(canReadPolicy);
  const [selectedRole, setSelectedRole] = useState<string>('operator_admin');
  const roleDetailQ = useRbacRoleDetail(selectedRole, canReadPolicy);
  const policiesQ = useRbacPolicies(canReadPolicy);
  const assignmentsQ = useRbacAssignments(canReadUsers);
  const auditQ = useRbacAudit(canReadPolicy);

  const grantMut = useGrantRbacPermission();
  const revokeMut = useRevokeRbacPermission();
  const assignRoleMut = useAssignUserRole();
  const upsertMembershipMut = useUpsertProjectMembership();
  const removeMembershipMut = useRemoveProjectMembership();

  const [notice, setNotice] = useState('');
  const [errorMsg, setErrorMsg] = useState('');
  const [policyRoleFilter, setPolicyRoleFilter] = useState<string>('all');
  const [userRoleDrafts, setUserRoleDrafts] = useState<Record<string, string>>({});
  const [memberUserId, setMemberUserId] = useState<string>('');
  const [memberProjectId, setMemberProjectId] = useState<string>('');
  const [memberRole, setMemberRole] = useState<string>('merchant_admin');

  const users = useMemo(() => assignmentsQ.data?.users ?? [], [assignmentsQ.data]);
  const projects = useMemo(() => assignmentsQ.data?.projects ?? [], [assignmentsQ.data]);
  const memberships = useMemo(() => assignmentsQ.data?.memberships ?? [], [assignmentsQ.data]);

  useEffect(() => {
    if (!memberUserId && users.length > 0) setMemberUserId(users[0].id ?? '');
  }, [users, memberUserId]);

  useEffect(() => {
    if (!memberProjectId && projects.length > 0) setMemberProjectId(projects[0].id);
  }, [projects, memberProjectId]);

  const userEmailById = useMemo(() => {
    const map = new Map<string, string>();
    for (const u of users) {
      if (u.id) map.set(u.id, u.email);
    }
    return map;
  }, [users]);

  const filteredPolicies = useMemo(() => {
    const all = policiesQ.data?.policies ?? [];
    if (policyRoleFilter === 'all') return all;
    return all.filter((p) => p.role === policyRoleFilter);
  }, [policiesQ.data, policyRoleFilter]);

  const policyColumns: Array<DataColumn<RbacPolicyTuple>> = [
    { key: 'scope', header: t.colScope, render: (row) => <Badge tone="neutral">{row.scope}</Badge> },
    { key: 'role', header: t.colRole, render: (row) => roleLabels[row.role] || row.role },
    { key: 'domain', header: t.colDomain, render: (row) => <span className="text-sm text-muted">{row.domain}</span> },
    { key: 'resource', header: t.colResource, render: (row) => row.resource },
    { key: 'action', header: t.colAction, render: (row) => row.action },
  ];

  const onGrant = (resource: string, action: string) => {
    setErrorMsg('');
    setNotice('');
    grantMut.mutate(
      { role: selectedRole, resource, action },
      {
        onSuccess: () =>
          setNotice(fill(t.grantSuccess, { resource, action, role: roleLabels[selectedRole] || selectedRole })),
        onError: (err) => setErrorMsg(err.message),
      },
    );
  };

  const onRevoke = (resource: string, action: string) => {
    setErrorMsg('');
    setNotice('');
    revokeMut.mutate(
      { role: selectedRole, resource, action },
      {
        onSuccess: () =>
          setNotice(fill(t.revokeSuccess, { resource, action, role: roleLabels[selectedRole] || selectedRole })),
        onError: (err) => setErrorMsg(err.message),
      },
    );
  };

  const onSaveUserRole = (userId: string, email: string, nextRole: string) => {
    setErrorMsg('');
    setNotice('');
    assignRoleMut.mutate(
      { userId, role: nextRole },
      {
        onSuccess: () => setNotice(fill(t.roleUpdated, { email })),
        onError: (err) => setErrorMsg(err.message),
      },
    );
  };

  const onAssignMembership = (event: FormEvent) => {
    event.preventDefault();
    if (!memberUserId || !memberProjectId) return;
    setErrorMsg('');
    setNotice('');
    upsertMembershipMut.mutate(
      { userId: memberUserId, projectId: memberProjectId, role: memberRole },
      {
        onSuccess: () => setNotice(t.membershipSaved),
        onError: (err) => setErrorMsg(err.message),
      },
    );
  };

  const onRemoveMembership = (userId: string, projectId: string) => {
    setErrorMsg('');
    setNotice('');
    removeMembershipMut.mutate(
      { userId, projectId },
      {
        onSuccess: () => setNotice(t.membershipRemoved),
        onError: (err) => setErrorMsg(err.message),
      },
    );
  };

  if (meQ.isLoading) {
    return (
      <SettingsPage title={page.title} sub={page.sub}>
        <Panel title={t.rolesTitle}>
          <p className="text-muted">{t.loading}</p>
        </Panel>
      </SettingsPage>
    );
  }

  if (meQ.isError) {
    return (
      <SettingsPage title={page.title} sub={page.sub}>
        <ErrorNote title="Could not load permissions" body={meQ.error.message} />
      </SettingsPage>
    );
  }

  if (!canReadPolicy) {
    return (
      <SettingsPage title={page.title} sub={page.sub}>
        <Panel title={t.rolesTitle}>
          <p className="text-muted">{t.forbidden}</p>
        </Panel>
      </SettingsPage>
    );
  }

  const roles = rolesQ.data?.roles ?? [];
  const detail = roleDetailQ.data;
  const auditEvents = auditQ.data?.events ?? [];

  return (
    <SettingsPage title={page.title} sub={page.sub}>
      {errorMsg ? <ErrorNote title="Action failed" body={errorMsg} /> : null}
      {notice ? (
        <Panel title={notice}>
          <span className="sr-only">{notice}</span>
        </Panel>
      ) : null}
      {!canUpdatePolicy ? (
        <Panel title={t.readOnlyNote}>
          <span className="sr-only">{t.readOnlyNote}</span>
        </Panel>
      ) : null}

      <Panel title={t.rolesTitle} sub={t.rolesSub}>
        {rolesQ.isLoading ? (
          <p className="text-muted">{t.loading}</p>
        ) : rolesQ.isError ? (
          <ErrorNote title="Could not load roles" body={rolesQ.error.message} />
        ) : (
          <div>
            {roles.map((r) => (
              <LedgerRow
                key={r.id}
                label={r.label}
                sub={`${r.description} (${fill(t.roleCount, { count: String(r.grantedCount) })})`}
              >
                <div className="flex items-center gap-2">
                  <Badge tone={r.scope === 'tenant' ? 'ok' : 'neutral'}>
                    {r.scope === 'tenant' ? t.scopeTenant : t.scopeProject}
                  </Badge>
                  <Button
                    type="button"
                    variant={selectedRole === r.id ? 'primary' : 'outline'}
                    onClick={() => setSelectedRole(r.id)}
                  >
                    {selectedRole === r.id ? 'Selected' : 'Inspect'}
                  </Button>
                </div>
              </LedgerRow>
            ))}
          </div>
        )}
      </Panel>

      <Panel
        title={fill(t.detailTitle, { role: roleLabels[selectedRole] || selectedRole })}
        sub={t.detailSub}
      >
        {roleDetailQ.isLoading ? (
          <p className="text-muted">{t.loading}</p>
        ) : roleDetailQ.isError ? (
          <ErrorNote title="Could not load role permissions" body={roleDetailQ.error.message} />
        ) : detail ? (
          <div className="grid gap-6 md:grid-cols-2">
            <div>
              <h3 className="mb-2 text-sm font-bold text-ink">{t.grantedTitle}</h3>
              {detail.granted.length === 0 ? (
                <EmptyState message={t.noGranted} />
              ) : (
                <div>
                  {detail.granted.map((p) => (
                    <LedgerRow key={`${p.resource}:${p.action}`} label={`${p.resource}:${p.action}`}>
                      {canUpdatePolicy ? (
                        <Button
                          type="button"
                          variant="outline"
                          disabled={revokeMut.isPending}
                          onClick={() => onRevoke(p.resource, p.action)}
                        >
                          {t.revokeAction}
                        </Button>
                      ) : null}
                    </LedgerRow>
                  ))}
                </div>
              )}
            </div>
            <div>
              <h3 className="mb-2 text-sm font-bold text-ink">{t.availableTitle}</h3>
              {detail.available.length === 0 ? (
                <EmptyState message={t.noAvailable} />
              ) : (
                <div>
                  {detail.available.map((p) => (
                    <LedgerRow key={`${p.resource}:${p.action}`} label={`${p.resource}:${p.action}`}>
                      {canUpdatePolicy ? (
                        <Button
                          type="button"
                          variant="outline"
                          disabled={grantMut.isPending}
                          onClick={() => onGrant(p.resource, p.action)}
                        >
                          {t.grantAction}
                        </Button>
                      ) : null}
                    </LedgerRow>
                  ))}
                </div>
              )}
            </div>
          </div>
        ) : null}
      </Panel>

      <Panel title={t.assignmentsTitle} sub={t.assignmentsSub}>
        {!canReadUsers ? (
          <p className="text-muted">{t.assignmentsForbidden}</p>
        ) : assignmentsQ.isLoading ? (
          <p className="text-muted">{t.loading}</p>
        ) : assignmentsQ.isError ? (
          <ErrorNote title="Could not load role assignments" body={assignmentsQ.error.message} />
        ) : (
          <div className="space-y-6">
            <div>
              {users.map((u) => {
                const uid = u.id ?? '';
                const draftRole = userRoleDrafts[uid] ?? u.role;
                return (
                  <LedgerRow
                    key={u.email}
                    label={u.email}
                    sub={roleLabels[u.role] || u.role}
                  >
                    {canUpdateUsers && uid ? (
                      <div className="flex items-center gap-2">
                        <Select
                          aria-label={`${t.userRoleLabel} for ${u.email}`}
                          value={draftRole}
                          onChange={(e) =>
                            setUserRoleDrafts((prev) => ({ ...prev, [uid]: e.target.value }))
                          }
                        >
                          {TENANT_AND_PROJECT_ROLES.map((r) => (
                            <option key={r} value={r}>
                              {roleLabels[r] || r}
                            </option>
                          ))}
                        </Select>
                        <Button
                          type="button"
                          variant="outline"
                          disabled={assignRoleMut.isPending || draftRole === u.role}
                          onClick={() => onSaveUserRole(uid, u.email, draftRole)}
                        >
                          {t.saveRole}
                        </Button>
                      </div>
                    ) : (
                      <Badge tone="neutral">{roleLabels[u.role] || u.role}</Badge>
                    )}
                  </LedgerRow>
                );
              })}
            </div>

            <div>
              <h3 className="mb-2 text-sm font-bold text-ink">{t.membershipsTitle}</h3>
              {memberships.length === 0 ? (
                <EmptyState message={t.membershipsEmpty} />
              ) : (
                <div>
                  {memberships.map((m) => (
                    <LedgerRow
                      key={`${m.userId}:${m.projectId}`}
                      label={userEmailById.get(m.userId) ?? m.userId}
                      sub={`${m.projectName || m.projectId} — ${roleLabels[m.role] || m.role}`}
                    >
                      {canUpdateUsers ? (
                        <Button
                          type="button"
                          variant="outline"
                          disabled={removeMembershipMut.isPending}
                          onClick={() => onRemoveMembership(m.userId, m.projectId)}
                        >
                          {t.removeMembership}
                        </Button>
                      ) : null}
                    </LedgerRow>
                  ))}
                </div>
              )}
            </div>

            {canUpdateUsers && users.length > 0 && projects.length > 0 ? (
              <form onSubmit={onAssignMembership} className="grid gap-3 md:grid-cols-4 md:items-end">
                <FormField label={t.userLabel}>
                  <Select value={memberUserId} onChange={(e) => setMemberUserId(e.target.value)}>
                    {users.map((u) => (
                      <option key={u.id ?? u.email} value={u.id ?? ''}>
                        {u.email}
                      </option>
                    ))}
                  </Select>
                </FormField>
                <FormField label={t.projectLabel}>
                  <Select value={memberProjectId} onChange={(e) => setMemberProjectId(e.target.value)}>
                    {projects.map((p) => (
                      <option key={p.id} value={p.id}>
                        {p.name}
                      </option>
                    ))}
                  </Select>
                </FormField>
                <FormField label={t.projectRoleLabel}>
                  <Select value={memberRole} onChange={(e) => setMemberRole(e.target.value)}>
                    {PROJECT_ROLES.map((r) => (
                      <option key={r} value={r}>
                        {roleLabels[r] || r}
                      </option>
                    ))}
                  </Select>
                </FormField>
                <Button type="submit" disabled={upsertMembershipMut.isPending}>
                  {t.assignMembership}
                </Button>
              </form>
            ) : null}
          </div>
        )}
      </Panel>

      <Panel title={t.policiesTitle} sub={t.policiesSub}>
        <div className="mb-3 max-w-xs">
          <FormField label={t.filterRoleLabel}>
            <Select value={policyRoleFilter} onChange={(e) => setPolicyRoleFilter(e.target.value)}>
              <option value="all">{t.allRoles}</option>
              {TENANT_AND_PROJECT_ROLES.map((r) => (
                <option key={r} value={r}>
                  {roleLabels[r] || r}
                </option>
              ))}
            </Select>
          </FormField>
        </div>
        {policiesQ.isLoading ? (
          <p className="text-muted">{t.loading}</p>
        ) : policiesQ.isError ? (
          <ErrorNote title="Could not load enforced policies" body={policiesQ.error.message} />
        ) : (
          <DataTable
            columns={policyColumns}
            rows={filteredPolicies}
            rowKey={(r) => `${r.scope}:${r.role}:${r.resource}:${r.action}`}
          />
        )}
      </Panel>

      <Panel title={t.auditTitle} sub={t.auditSub}>
        {auditQ.isLoading ? (
          <p className="text-muted">{t.loading}</p>
        ) : auditQ.isError ? (
          <ErrorNote title="Could not load RBAC audit log" body={auditQ.error.message} />
        ) : auditEvents.length === 0 ? (
          <EmptyState message={t.auditEmpty} />
        ) : (
          <div>
            {auditEvents.map((ev) => (
              <LedgerRow
                key={ev.id}
                label={ev.action}
                sub={`${new Date(ev.createdAt).toLocaleString()} — ${JSON.stringify(ev.details)}`}
              />
            ))}
          </div>
        )}
      </Panel>
    </SettingsPage>
  );
}
