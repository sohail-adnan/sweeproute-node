import { StatusBadge, MutationButton, FormField, Input, Select, LedgerRow, Panel, QueryContent, Button, ConfirmDialog, DialogShell, DialogCloseButton } from '../components/ui';
import { useState, type FormEvent } from 'react';
import { pageById } from '../config/nav';
import { fill, text } from '../config/text';
import { SettingsPage } from '../layouts/settings-page';
import { ApiError } from '../lib/api/client';
import { useInviteUser, useOperatorPasswordReset, useUsers } from '../lib/api/hooks';
import type { UserSummary } from '../lib/api/types';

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
  const operatorReset = useOperatorPasswordReset();

  const [email, setEmail] = useState('');
  const [password, setPassword] = useState('');
  const [role, setRole] = useState<string>('operator_admin');
  const [msg, setMsg] = useState('');

  // Operator-initiated reset (N-A1): the confirm target, then the
  // revealed link. The link lives only in this state — closing the
  // reveal dialog clears it, and nothing on this page can fetch it
  // back (the server stores only its hash), so the reveal is once
  // by construction, not by a flag.
  const [resetTarget, setResetTarget] = useState<UserSummary | null>(null);
  const [revealed, setRevealed] = useState<{ email: string; link: string } | null>(null);
  const [copied, setCopied] = useState(false);

  const users = usersQ.data?.users ?? [];

  const onConfirmReset = () => {
    if (!resetTarget?.id) return;
    const target = resetTarget;
    const targetId = resetTarget.id;
    operatorReset.mutate(targetId, {
      onSuccess: (data) => {
        setResetTarget(null);
        setCopied(false);
        setRevealed({
          email: target.email,
          link: `${window.location.origin}${data.resetPath}`,
        });
      },
      onError: (err) => {
        setResetTarget(null);
        setMsg(err.message);
      },
    });
  };

  const onCopyLink = async () => {
    if (!revealed) return;
    try {
      await navigator.clipboard.writeText(revealed.link);
      setCopied(true);
    } catch {
      setCopied(false);
    }
  };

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
                <div className="flex items-center justify-end gap-2">
                  <StatusBadge status={u.totpEnabled ? 'live' : 'pending'} />
                  {u.id ? (
                    <Button variant="ghost" size="sm" onClick={() => setResetTarget(u)}>
                      {t.resetAction}
                    </Button>
                  ) : null}
                </div>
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

      <ConfirmDialog
        open={resetTarget !== null}
        onOpenChange={(open) => {
          if (!open) setResetTarget(null);
        }}
        title={fill(t.resetConfirmTitle, { email: resetTarget?.email ?? '' })}
        body={t.resetConfirmBody}
        confirmLabel={t.resetConfirmLabel}
        cancelLabel={t.resetCancelLabel}
        danger
        onConfirm={onConfirmReset}
        action={{ mutation: operatorReset, labels: t.resetActionLabels }}
      />

      <DialogShell
        open={revealed !== null}
        onOpenChange={(open) => {
          if (!open) setRevealed(null);
        }}
        title={t.revealTitle}
        body={fill(t.revealBody, { email: revealed?.email ?? '' })}
      >
        <FormField label={t.revealLinkLabel}>
          <Input name="resetLink" readOnly value={revealed?.link ?? ''} />
        </FormField>
        <div className="mt-4 flex flex-wrap justify-end gap-2">
          <Button variant="outline" onClick={onCopyLink}>
            {copied ? t.copiedAction : t.copyAction}
          </Button>
          <DialogCloseButton>
            <Button variant="primary">{t.revealClose}</Button>
          </DialogCloseButton>
        </div>
      </DialogShell>
    </SettingsPage>
  );
}
