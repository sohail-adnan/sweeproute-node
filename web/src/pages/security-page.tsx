import { StatusBadge, FormField, Input, LedgerRow, Panel } from '../components/ui';
import { Button, MutationButton } from '../components/ui/button';
import { useState, type FormEvent } from 'react';
import { useNavigate } from 'react-router-dom';
import { pageById } from '../config/nav';
import { text } from '../config/text';
import { SettingsPage } from '../layouts/settings-page';
import {
  useChangePassword,
  useOverview,
  useTotpDisable,
  useTotpSetup,
  useTotpVerify,
} from '../lib/api/hooks';

// Security (packet F4): the retired pageSecurity() — four panels.
// "Your sign in" reads the session user from the same overview read
// the shell uses (the retired page read the shell's state.user, the
// same record). Change password posts the retired body and, on the
// server's answer, shows its message and returns to the sign-in
// page after a short pause — the retired page's timed doLogout(false):
// no logout call, the password change already ended every session
// server-side. The two-factor panels carry the retired setup →
// shown-once secret → verify flow and the disable form; the
// two-factor state shown is the overview record, updated in place on
// a successful verify or disable, as the retired page updated its
// state.user.
export function SecurityPage() {
  const page = pageById('security');
  const t = text.admin.security;
  const roles = text.admin.roleLabels;
  const navigate = useNavigate();
  const overviewQ = useOverview();
  const changePassword = useChangePassword();
  const totpSetup = useTotpSetup();
  const totpVerify = useTotpVerify();
  const totpDisable = useTotpDisable();

  const user = overviewQ.data?.user;
  const [totpOverride, setTotpOverride] = useState<boolean | null>(null);
  const totpEnabled = totpOverride ?? user?.totpEnabled ?? false;

  const [currentPassword, setCurrentPassword] = useState('');
  const [newPassword, setNewPassword] = useState('');
  const [pwMsg, setPwMsg] = useState('');

  const [setupPassword, setSetupPassword] = useState('');
  const [currentCode, setCurrentCode] = useState('');
  const [secret, setSecret] = useState('');
  const [verifyCode, setVerifyCode] = useState('');
  const [totpMsg, setTotpMsg] = useState('');

  const [disablePassword, setDisablePassword] = useState('');
  const [disableCode, setDisableCode] = useState('');

  const onChangePassword = (event: FormEvent) => {
    event.preventDefault();
    changePassword.mutate(
      { currentPassword, newPassword },
      {
        onSuccess: (res) => {
          setPwMsg(res.message);
          setTimeout(() => {
            navigate('/login');
          }, 1200);
        },
        onError: (err) => setPwMsg(err.message),
      },
    );
  };

  const onTotpSetup = (event: FormEvent) => {
    event.preventDefault();
    totpSetup.mutate(
      currentCode ? { password: setupPassword, currentCode } : { password: setupPassword },
      {
        onSuccess: (res) => {
          setSecret(res.base32Secret);
          setTotpMsg(t.afterSetup);
        },
        onError: (err) => setTotpMsg(err.message),
      },
    );
  };

  const onTotpVerify = (event: FormEvent) => {
    event.preventDefault();
    totpVerify.mutate(
      { code: verifyCode },
      {
        onSuccess: () => {
          setTotpMsg(t.verified);
          setTotpOverride(true);
          setSecret('');
          setVerifyCode('');
        },
        onError: (err) => setTotpMsg(err.message),
      },
    );
  };

  const onTotpDisable = (event: FormEvent) => {
    event.preventDefault();
    totpDisable.mutate(
      { password: disablePassword, code: disableCode },
      {
        onSuccess: () => {
          setTotpMsg(t.disabled);
          setTotpOverride(false);
        },
        onError: (err) => setTotpMsg(err.message),
      },
    );
  };

  return (
    <SettingsPage title={page.title} sub={page.sub}>
      <Panel title={t.signInTitle}>
        <div>
          <LedgerRow label={t.emailLabel} sub={user?.email || t.emailFallback} />
          <LedgerRow
            label={t.roleLabel}
            sub={user?.role ? roles[user.role] || t.roleFallback : t.roleFallback}
          />
          <LedgerRow label={t.twoFactorLabel} sub={totpEnabled ? t.twoFactorOn : t.twoFactorOff}>
            <StatusBadge status={totpEnabled ? 'live' : 'pending'} />
          </LedgerRow>
        </div>
      </Panel>

      <Panel title={t.changeTitle}>
        <form onSubmit={onChangePassword}>
          <FormField label={t.currentPasswordLabel}>
            <Input
              name="currentPassword"
              type="password"
              required
              autoComplete="current-password"
              value={currentPassword}
              onChange={(e) => setCurrentPassword(e.target.value)}
            />
          </FormField>
          <FormField label={t.newPasswordLabel}>
            <Input
              name="newPassword"
              type="password"
              required
              minLength={12}
              autoComplete="new-password"
              value={newPassword}
              onChange={(e) => setNewPassword(e.target.value)}
            />
          </FormField>
          <p className="mb-3 text-sm text-muted">{t.changeNote}</p>
          <Button variant="primary" type="submit">
            {t.changeSubmit}
          </Button>
          <p className="mt-2 text-sm text-muted" role="status">
            {pwMsg}
          </p>
        </form>
      </Panel>

      <Panel title={t.totpTitle} sub={t.totpSub}>
        <form onSubmit={onTotpSetup}>
          <FormField label={t.setupPasswordLabel}>
            <Input
              name="password"
              type="password"
              required
              autoComplete="current-password"
              value={setupPassword}
              onChange={(e) => setSetupPassword(e.target.value)}
            />
          </FormField>
          <FormField label={t.currentCodeLabel}>
            <Input
              name="currentCode"
              maxLength={6}
              pattern="[0-9]{6}"
              inputMode="numeric"
              value={currentCode}
              onChange={(e) => setCurrentCode(e.target.value)}
            />
          </FormField>
          <MutationButton
          labels={t.setupAction}
          mutation={totpSetup}
            variant="ghost"
            type="submit">
            {t.setupSubmit}
          </MutationButton>
        </form>
        {secret ? (
          <>
            <div className="mt-3">
              <p>
                <strong>{t.secretTitle}</strong>
              </p>
              <p className="wrap-anywhere">{secret}</p>
            </div>
            <form onSubmit={onTotpVerify} className="mt-3">
              <FormField label={t.codeLabel}>
                <Input
                  name="code"
                  maxLength={6}
                  pattern="[0-9]{6}"
                  inputMode="numeric"
                  required
                  value={verifyCode}
                  onChange={(e) => setVerifyCode(e.target.value)}
                />
              </FormField>
              <MutationButton
              mutation={totpVerify}
              labels={t.verifyAction}
                variant="primary"
                type="submit">
                {t.verifySubmit}
              </MutationButton>
            </form>
          </>
        ) : null}
        <p className="mt-2 text-sm text-muted" role="status">
          {totpMsg}
        </p>
      </Panel>

      <Panel title={t.disableTitle} sub={t.disableSub}>
        <form onSubmit={onTotpDisable}>
          <FormField label={t.disablePasswordLabel}>
            <Input
              name="password"
              type="password"
              required
              autoComplete="current-password"
              value={disablePassword}
              onChange={(e) => setDisablePassword(e.target.value)}
            />
          </FormField>
          <FormField label={t.disableCodeLabel}>
            <Input
              name="code"
              maxLength={6}
              pattern="[0-9]{6}"
              inputMode="numeric"
              required
              value={disableCode}
              onChange={(e) => setDisableCode(e.target.value)}
            />
          </FormField>
          <MutationButton
            variant="danger"
            type="submit"
          labels={t.disableAction}
          mutation={totpDisable}>
            {t.disableSubmit}
          </MutationButton>
        </form>
      </Panel>
    </SettingsPage>
  );
}
