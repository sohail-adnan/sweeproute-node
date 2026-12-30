import { useState, type FormEvent } from 'react';
import { Navigate, useNavigate } from 'react-router-dom';
import { Button } from '../components/ui/button';
import { FormField, Input, Select } from '../components/ui/form-field';
import { PageHead } from '../components/ui/page-head';
import { Panel } from '../components/ui/panel';
import { text } from '../config/text';
import { useSetup, useSetupStatus } from '../lib/api/hooks';
import type { SetupRequest } from '../lib/api/types';

// Setup (packet F1): the retired shell's first-run form, behaviour
// identical — same fields in the same order (setup token, business
// name, mode, the optional operator fee wallet, email, password of at
// least 12 characters), same route, same wording. An empty fee-wallet
// box is left out of the request, exactly as the retired form dropped
// it; a failure shows the server's message under the button.
export function SetupPage() {
  const t = text.standalone.setup;
  const status = useSetupStatus();
  const setup = useSetup();
  const navigate = useNavigate();
  const [setupToken, setSetupToken] = useState('');
  const [tenantName, setTenantName] = useState('');
  const [mode, setMode] = useState('hybrid');
  const [operatorCollector, setOperatorCollector] = useState('');
  const [email, setEmail] = useState('');
  const [password, setPassword] = useState('');
  const [error, setError] = useState('');

  // The standalone boot rules, as the retired showAuth() applied
  // them: a live session goes to the dashboard, and an initialized
  // node goes to Login — setup runs once, on a fresh node only.
  if (status.data?.user) {
    return <Navigate to="/" replace />;
  }
  if (status.data?.initialized) {
    return <Navigate to="/login" replace />;
  }

  const onSubmit = (event: FormEvent) => {
    event.preventDefault();
    setError('');
    const body: SetupRequest = { setupToken, tenantName, mode, email, password };
    if (operatorCollector) {
      body.operatorCollector = operatorCollector;
    }
    setup.mutate(body, {
      onSuccess: () => {
        navigate('/');
      },
      onError: (err) => {
        setError(err.message);
      },
    });
  };

  return (
    <>
      <PageHead title={t.title} sub={t.sub} />
      <Panel>
        <form onSubmit={onSubmit}>
          <FormField label={t.tokenLabel}>
            <Input
              name="setupToken"
              type="password"
              required
              autoComplete="off"
              value={setupToken}
              onChange={(e) => setSetupToken(e.target.value)}
            />
          </FormField>
          <FormField label={t.businessLabel}>
            <Input
              name="tenantName"
              required
              placeholder={t.businessPlaceholder}
              value={tenantName}
              onChange={(e) => setTenantName(e.target.value)}
            />
          </FormField>
          <FormField label={t.modeLabel}>
            <Select name="mode" value={mode} onChange={(e) => setMode(e.target.value)}>
              {Object.entries(text.overview.thisNode.modes).map(([value, label]) => (
                <option key={value} value={value}>
                  {label}
                </option>
              ))}
            </Select>
          </FormField>
          <FormField label={t.collectorLabel}>
            <Input
              name="operatorCollector"
              placeholder={t.collectorPlaceholder}
              value={operatorCollector}
              onChange={(e) => setOperatorCollector(e.target.value)}
            />
          </FormField>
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
              minLength={12}
              autoComplete="new-password"
              value={password}
              onChange={(e) => setPassword(e.target.value)}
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
        </form>
      </Panel>
    </>
  );
}
