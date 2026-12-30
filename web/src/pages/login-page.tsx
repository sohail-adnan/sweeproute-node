import { useState, type FormEvent } from 'react';
import { Navigate, useNavigate } from 'react-router-dom';
import { Button } from '../components/ui/button';
import { FormField, Input } from '../components/ui/form-field';
import { PageHead } from '../components/ui/page-head';
import { Panel } from '../components/ui/panel';
import { text } from '../config/text';
import { ApiError } from '../lib/api/client';
import { useLogin, useSetupStatus } from '../lib/api/hooks';
import type { LoginRequest } from '../lib/api/types';

// Login (packet F1): the retired shell's sign-in form, behaviour
// identical — same fields (email, password, the optional two-factor
// code), same routes, same wording. An empty two-factor box is left
// out of the request, exactly as the retired form dropped it; a 401
// shows the one plain-English line, any other failure shows the
// server's message. There is no email reset, and the page says so.
export function LoginPage() {
  const t = text.standalone.login;
  const status = useSetupStatus();
  const login = useLogin();
  const navigate = useNavigate();
  const [email, setEmail] = useState('');
  const [password, setPassword] = useState('');
  const [totpCode, setTotpCode] = useState('');
  const [error, setError] = useState('');

  // The standalone boot rules, as the retired showAuth() applied
  // them: a live session goes to the dashboard, and a node that is
  // not initialized yet goes to Setup first.
  if (status.data?.user) {
    return <Navigate to="/" replace />;
  }
  if (status.data && !status.data.initialized) {
    return <Navigate to="/setup" replace />;
  }

  const onSubmit = (event: FormEvent) => {
    event.preventDefault();
    setError('');
    const body: LoginRequest = { email, password };
    if (totpCode) {
      body.totpCode = totpCode;
    }
    login.mutate(body, {
      onSuccess: () => {
        navigate('/');
      },
      onError: (err) => {
        setError(err instanceof ApiError && err.status === 401 ? t.wrongCredentials : err.message);
      },
    });
  };

  return (
    <>
      <PageHead title={t.title} sub={t.sub} />
      <Panel>
        <form onSubmit={onSubmit}>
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
          <FormField label={t.passwordLabel}>
            <Input
              name="password"
              type="password"
              required
              autoComplete="current-password"
              value={password}
              onChange={(e) => setPassword(e.target.value)}
            />
          </FormField>
          <FormField label={t.totpLabel}>
            <Input
              name="totpCode"
              maxLength={6}
              pattern="[0-9]{6}"
              inputMode="numeric"
              placeholder={t.totpPlaceholder}
              autoComplete="one-time-code"
              value={totpCode}
              onChange={(e) => setTotpCode(e.target.value)}
            />
          </FormField>
          <Button type="submit" variant="primary">
            {t.submit}
          </Button>
          {error ? (
            <p className="mt-3 font-bold text-danger" role="alert">
              {error}
            </p>
          ) : null}
          <p className="mt-3 text-sm text-muted">{t.forgotNote}</p>
        </form>
      </Panel>
    </>
  );
}
