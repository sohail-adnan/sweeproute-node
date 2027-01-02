import { useEffect, useState, type FormEvent } from 'react';
import { Link, useNavigate, useSearchParams } from 'react-router-dom';
import { Button } from '../components/ui/button';
import { FormField, Input } from '../components/ui/form-field';
import { PageHead } from '../components/ui/page-head';
import { Panel } from '../components/ui/panel';
import { text } from '../config/text';
import { ApiError } from '../lib/api/client';
import { usePasswordResetComplete, usePasswordResetRequest } from '../lib/api/hooks';

// Forgot password (story U1): request + complete on the node's one
// session system, as two states of one page (WA-2). State 1 posts
// the account email; the server answers the same generic line
// whether or not the account exists, and the reset code travels
// only inside the email the outbox sends. Only a successful request
// moves the page to state 2, which posts the code with a new
// password; the server claims the code atomically, ends every
// session, and the operator signs in with the new password. State 2
// offers a plain way back to state 1 to request another code. A
// code arriving in the ?token= link is that request already made,
// so the page opens in state 2 for it; the code is read once into
// the form and immediately removed from the address bar, and it is
// never written to browser storage or kept after the flow ends.
// Presentation state only (React's own useState — no library serves
// a two-state page switch better); the API contract is unchanged.
// The message lines keep this page's established shape, the one the
// shared FormMessage component was extracted from: a status line
// for the generic answer, a bold danger alert for a refusal.
export function ForgotPasswordPage() {
  const t = text.standalone.forgotPassword;
  const [params] = useSearchParams();
  const navigate = useNavigate();
  const request = usePasswordResetRequest();
  const complete = usePasswordResetComplete();
  const [email, setEmail] = useState('');
  const [token, setToken] = useState(() => params.get('token') ?? '');
  const [requested, setRequested] = useState(() => Boolean(params.get('token')));
  const [newPassword, setNewPassword] = useState('');
  const [confirmPassword, setConfirmPassword] = useState('');
  const [error, setError] = useState('');
  const [done, setDone] = useState(false);

  // The code has been copied into form state; drop it from the URL
  // so it does not linger in the address bar or history.
  useEffect(() => {
    if (params.get('token')) {
      navigate('/forgot-password', { replace: true });
    }
    // Run once on mount: the token was captured by the initializer.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const onRequest = (event: FormEvent) => {
    event.preventDefault();
    setError('');
    request.mutate(
      { email },
      {
        onSuccess: () => setRequested(true),
        onError: (err) => setError(err.message),
      },
    );
  };

  const onRequestAnother = () => {
    // Back to state 1: the old code and the message lines are
    // dropped; the email stays, so a fresh code is one submit away.
    setToken('');
    setError('');
    setRequested(false);
  };

  const onComplete = (event: FormEvent) => {
    event.preventDefault();
    setError('');
    if (newPassword !== confirmPassword) {
      setError(t.mismatch);
      return;
    }
    complete.mutate(
      { token: token.trim(), newPassword },
      {
        onSuccess: () => {
          // The code and passwords leave page state the moment the
          // flow ends; nothing about them is stored anywhere.
          setToken('');
          setNewPassword('');
          setConfirmPassword('');
          setDone(true);
        },
        onError: (err) => {
          setError(err instanceof ApiError ? err.message : t.mismatch);
        },
      },
    );
  };

  if (done) {
    return (
      <>
        <PageHead title={t.title} sub={t.sub} />
        <Panel>
          <p role="status">{t.done}</p>
          <p className="mt-3 text-sm">
            <Link to="/login">{t.signInLink}</Link>
          </p>
        </Panel>
      </>
    );
  }

  return (
    <>
      <PageHead title={t.title} sub={t.sub} />
      {requested ? (
        <Panel>
          <p className="text-sm text-muted" role="status">
            {t.requested}
          </p>
          <form onSubmit={onComplete} className="mt-3">
            <FormField label={t.codeLabel}>
              <Input
                name="token"
                required
                autoComplete="one-time-code"
                value={token}
                onChange={(e) => setToken(e.target.value)}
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
            <FormField label={t.confirmPasswordLabel}>
              <Input
                name="confirmPassword"
                type="password"
                required
                minLength={12}
                autoComplete="new-password"
                value={confirmPassword}
                onChange={(e) => setConfirmPassword(e.target.value)}
              />
            </FormField>
            {error ? (
              <p className="mb-3 font-bold text-danger" role="alert">
                {error}
              </p>
            ) : null}
            <Button type="submit" variant="primary">
              {t.completeSubmit}
            </Button>
            <p className="mt-3 text-sm">
              <Link to="/login">{t.signInLink}</Link>
            </p>
            <p className="mt-3 text-sm">
              <Button type="button" variant="ghost" onClick={onRequestAnother}>
                {text.forgotPasswordActions.requestAnother}
              </Button>
            </p>
          </form>
        </Panel>
      ) : (
        <Panel>
          <form onSubmit={onRequest}>
            <FormField label={t.emailLabel}>
              <Input
                name="email"
                type="email"
                required
                autoComplete="username"
                value={email}
                onChange={(e) => setEmail(e.target.value)}
              />
            </FormField>
            <Button type="submit" variant="primary">
              {t.requestSubmit}
            </Button>
            <p className="mt-3 text-sm">
              <Link to="/login">{t.signInLink}</Link>
            </p>
          </form>
          {error ? (
            <p className="mt-3 font-bold text-danger" role="alert">
              {error}
            </p>
          ) : null}
        </Panel>
      )}
    </>
  );
}
