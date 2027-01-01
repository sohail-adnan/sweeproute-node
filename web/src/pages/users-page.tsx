import { StatusBadge, MutationButton, FormField, Input, Select, LedgerRow, Panel, QueryContent } from '../components/ui';
import { useState, type FormEvent } from 'react';
import { pageById } from '../config/nav';
import { fill, text } from '../config/text';
import { SettingsPage } from '../layouts/settings-page';
import { ApiError } from '../lib/api/client';
import { useInviteUser, useUsers } from '../lib/api/hooks';

const INVITE_ROLES = ['operator_admin', 'merchant_admin', 'project_lead', 'viewer'] as const;

// Users (packet F4): the retired pageUsers() — the tenant's user
// list (email, plain role label, two-factor state and badge), then
// the invite form. A refused list read keeps the retired wording
// split: the role line on a 403, the could-not-load line otherwise,
// and the invite form renders either way, as the retired page
// appended it unconditionally. A successful invite shows the
// retired line, clears the form and re-reads the list (the hook's
// invalidation), exactly as the retired page re-opened itself.
export function UsersPage() {
  const page = pageById('users');
  const t = text.admin.users;
  const roles = text.admin.roleLabels;
  const usersQ = useUsers();
  const invite = useInviteUser();

  const [email, setEmail] = useState('');
  const [password, setPassword] = useState('');
  const [role, setRole] = useState<string>('operator_admin');
  const [msg, setMsg] = useState('');

  const users = usersQ.data?.users ?? [];

  const onInvite = (event: FormEvent) => {
    event.preventDefault();
    invite.mutate(
      { email, password, role },
      {
        onSuccess: () => {
          setMsg(t.invited);
          setEmail('');
          setPassword('');
          setRole('operator_admin');
        },
        onError: (err) => setMsg(err.message),
      },
    );
  };

  return (
    <SettingsPage title={page.title} sub={page.sub}>
      <Panel title={t.panelTitle} sub={t.panelSub}>
        <QueryContent
          loading={usersQ.isLoading}
          loadingMessage={t.loading}
          error={
            usersQ.isError ? (
          <p className="text-muted">
            {usersQ.error instanceof ApiError && usersQ.error.status === 403
              ? t.forbidden
              : fill(t.loadFailed, { message: usersQ.error.message })}
          </p>
            ) : null
          }
        >
          <div>
            {users.map((u) => (
              <LedgerRow
                key={u.email}
                label={u.email}
                sub={fill(t.rowSub, {
                  role: roles[u.role] || u.role,
                  state: u.totpEnabled ? t.twoFactorOn : t.twoFactorOff,
                })}
              >
                <StatusBadge status={u.totpEnabled ? 'live' : 'pending'} />
              </LedgerRow>
            ))}
          </div>
        </QueryContent>
      </Panel>

      <Panel title={t.inviteTitle} sub={t.inviteSub}>
        <form onSubmit={onInvite}>
          <FormField label={t.emailLabel}>
            <Input
              name="email"
              type="email"
              required
              value={email}
              onChange={(e) => setEmail(e.target.value)}
            />
          </FormField>
          <FormField label={t.passwordLabel}>
            <Input
              name="password"
              type="password"
              required
              minLength={12}
              autoComplete="new-password"
              value={password}
              onChange={(e) => setPassword(e.target.value)}
            />
          </FormField>
          <FormField label={t.roleLabel}>
            <Select name="role" value={role} onChange={(e) => setRole(e.target.value)}>
              {INVITE_ROLES.map((r) => (
                <option key={r} value={r}>
                  {t.roleOptions[r]}
                </option>
              ))}
            </Select>
          </FormField>
          <p className="mb-3 text-sm text-muted">{t.inviteNote}</p>
          <MutationButton
          labels={t.inviteAction}
          mutation={invite}
            variant="primary"
            type="submit">
            {t.inviteSubmit}
          </MutationButton>
          <p className="mt-2 text-sm text-muted" role="status">
            {msg}
          </p>
        </form>
      </Panel>
    </SettingsPage>
  );
}
