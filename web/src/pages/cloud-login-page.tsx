import { useState, type FormEvent } from 'react';
import { Navigate, useNavigate, useSearchParams } from 'react-router-dom';
import { Button } from '../components/ui/button';
import { FormField, Input } from '../components/ui/form-field';
import { PageHead } from '../components/ui/page-head';
import { Panel } from '../components/ui/panel';
import { text } from '../config/text';
import { api, ApiError } from '../lib/api/client';
import { hasCloudSession, setCloudAdminToken } from '../lib/api/cloud-session';
import { safeReturnTo } from '../lib/return-to';

// Cloud login (story U1). The cloud's auth shape is a bearer admin
// token resolved by the Worker's admin identity list — no accounts,
// no passwords, no sessions — so this screen binds that credential
// through the same look and components as the node login. The token
// is proven against the Worker's own admin route
// (GET /admin/credential-health, gateway rule: Caller::Admin) before
// it is accepted, and then kept in memory in this tab only (see
// cloud-session.ts): never in browser storage, never in a cookie.
// Sign-up and password reset do not exist in this edition — the
// screen says why instead of faking them (the registry records both
// as excluded for the cloud edition).
export function CloudLoginPage() {
  const t = text.standalone.cloudLogin;
  const loginText = text.standalone.login;
  const navigate = useNavigate();
  const [params] = useSearchParams();
  const next = safeReturnTo(params.get('next'));
  const expired = params.get('reason') === 'expired';
  const [token, setToken] = useState('');
  const [error, setError] = useState('');
  const [checking, setChecking] = useState(false);
  // Captured once on mount: a visitor already holding a proven
  // session goes straight back in. It is deliberately NOT re-read
  // on every render — during the submit below the token is held
  // before it is proven, and the screen must not navigate away
  // until the proof returns.
  const [alreadySignedIn] = useState(hasCloudSession);

  if (alreadySignedIn) {
    return <Navigate to={next} replace />;
  }

  const onSubmit = async (event: FormEvent) => {
    event.preventDefault();
    setError('');
    setChecking(true);
    // Prove the credential against the cloud's own admin route
    // before holding it: a refused token is never kept.
    setCloudAdminToken(token);
    try {
      await api.get('/admin/credential-health');
      setToken('');
      navigate(next);
    } catch (err) {
      setCloudAdminToken(null);
      setToken('');
      // C-AUTH Part 2 (cloud issue 246): the failure states stay
      // distinct on this screen. A 401 is a refused token, shown
      // as such. A 503 from the credential check is a server
      // configuration fault (the malformed admin identities
      // configuration): it falls through to the server's own
      // message below, which since Part 2 is the clear
      // operational text — the configuration is invalid and the
      // operator must fix it — instead of the opaque
      // "internal error" the Worker's 5xx sanitiser used to
      // substitute for it.
      setError(
        err instanceof ApiError && err.status === 401 ? t.wrongToken : err instanceof Error ? err.message : t.wrongToken,
      );
    } finally {
      setChecking(false);
    }
  };

  return (
    <>
      <PageHead title={t.title} sub={t.sub} />
      <Panel>
        <form onSubmit={onSubmit}>
          {expired ? (
            <p className="mb-3 text-sm text-muted" role="status">
              {loginText.sessionExpired}
            </p>
          ) : null}
          <FormField label={t.tokenLabel}>
            <Input
              name="adminToken"
              type="password"
              required
              placeholder={t.tokenPlaceholder}
              autoComplete="off"
              value={token}
              onChange={(e) => setToken(e.target.value)}
            />
          </FormField>
          <Button type="submit" variant="primary" disabled={checking}>
            {t.submit}
          </Button>
          {error ? (
            <p className="mt-3 font-bold text-danger" role="alert">
              {error}
            </p>
          ) : null}
          <p className="mt-3 text-sm text-muted">{t.noSignup}</p>
          <p className="mt-3 text-sm text-muted">{t.noReset}</p>
        </form>
      </Panel>
    </>
  );
}
