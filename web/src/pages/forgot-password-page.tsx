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
// session system. Step 1 posts the account email; the server answers
// the same generic line whether or not the account exists, and the
// reset code travels only inside the email the outbox sends. Step 2
// posts the code with a new password; the server claims the code
// atomically, ends every session, and the operator signs in with the
// new password. A code arriving in the ?token= link is read once
// into the form and immediately removed from the address bar, and
// the code is never written to browser storage or kept after the
// flow completes.
export function ForgotPasswordPage() {
  const t = text.standalone.forgotPassword;
  const [params] = useSearchParams();
  const navigate = useNavigate();
  const request = usePasswordResetRequest();
  const complete = usePasswordResetComplete();
  const [email, setEmail] = useState('');
  const [requested, setRequested] = useState(false);
  const [token, setToken] = useState(() => params.get('token') ?? '');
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

  return (
    <>
      <PageHead title={t.title} sub={t.sub} />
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
          {requested ? (
            <p className="mt-3 text-sm text-muted" role="status">
              {t.requested}
            </p>
          ) : null}
        </form>
      </Panel>
      <Panel>
        {done ? (
          <>
            <p role="status">{t.done}</p>
            <p className="mt-3 text-sm">
              <Link to="/login">{t.signInLink}</Link>
            </p>
          </>
        ) : (
          <form onSubmit={onComplete}>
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
            <Button type="submit" variant="primary">
              {t.completeSubmit}
            </Button>
            {error ? (
              <p className="mt-3 font-bold text-danger" role="alert">
                {error}
              </p>
            ) : null}
            <p className="mt-3 text-sm">
              <Link to="/login">{t.signInLink}</Link>
            </p>
          </form>
        )}
      </Panel>
    </>
  );
}
