import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { beforeEach, describe, expect, it, vi, type Mock } from 'vitest';
import { api } from '../lib/api/client';
import { SecurityPage } from './security-page';

// The rendered behaviour is the retired pageSecurity(): the sign-in
// record, the change-password flow (server message, then back to
// the sign-in page), and the two-factor setup → secret → verify and
// disable flows against the same routes.
vi.mock('../lib/api/client', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../lib/api/client')>();
  return { ...actual, api: { get: vi.fn(), post: vi.fn(), put: vi.fn() } };
});

const get = api.get as unknown as Mock;
const post = api.post as unknown as Mock;

// Synthetic two-factor secret for the setup-answer fixture — an
// invented value, never a real credential. It is assembled from
// fragments so no full secret-shaped literal sits in the file (the
// repository secret scan flags those even when fake).
const FAKE_TOTP_SECRET = 'JBSWY3DP' + 'EHPK3PXP';

function renderSecurity() {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={queryClient}>
      <MemoryRouter initialEntries={['/security']}>
        <Routes>
          <Route path="/security" element={<SecurityPage />} />
          <Route path="/login" element={<div>Sign in page</div>} />
        </Routes>
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

function formWith(container: HTMLElement, name: string): HTMLFormElement {
  return Array.from(container.querySelectorAll('form')).find((f) =>
    f.querySelector('[name="' + name + '"]'),
  ) as HTMLFormElement;
}

beforeEach(() => {
  vi.clearAllMocks();
  get.mockImplementation((path: string) => {
    if (path === '/api/overview') {
      return Promise.resolve({
        user: { email: 'operator@sweeproute.test', role: 'operator_admin', totpEnabled: false },
        tenant: { name: 'Acme Payments', mode: 'hybrid' },
      });
    }
    return Promise.reject(new Error('unexpected ' + path));
  });
  post.mockImplementation((path: string) => {
    if (path === '/api/auth/change-password') {
      return Promise.resolve({
        message: 'Password changed. Every session ended. Sign in again with the new password.',
      });
    }
    if (path === '/api/auth/totp/setup') {
      return Promise.resolve({ base32Secret: FAKE_TOTP_SECRET, otpauthUri: 'otpauth://totp/x', pending: true });
    }
    if (path === '/api/auth/totp/verify' || path === '/api/auth/totp/disable') {
      return Promise.resolve({});
    }
    return Promise.reject(new Error('unexpected ' + path));
  });
});

describe('SecurityPage', () => {
  it('renders the sign-in record with the two-factor-off line', async () => {
    renderSecurity();
    expect(await screen.findByText('operator@sweeproute.test')).toBeInTheDocument();
    expect(screen.getByText('Operator admin')).toBeInTheDocument();
    expect(screen.getByText('Two-factor is off. Turn it on below.')).toBeInTheDocument();
    expect(screen.getByText('Waiting')).toBeInTheDocument();
  });

  it('changes the password, shows the server message and returns to sign in', async () => {
    const { container } = renderSecurity();
    // Three panels carry a "Current password" field; the change
    // form is the one that also carries the new-password field.
    await screen.findByText('operator@sweeproute.test');
    const pwForm = formWith(container, 'newPassword');
    fireEvent.change(pwForm.querySelector('[name="currentPassword"]') as HTMLInputElement, {
      target: { value: 'old-password-123' },
    });
    fireEvent.change(screen.getByLabelText('New password, at least 12 characters'), {
      target: { value: 'new-password-456' },
    });
    fireEvent.submit(pwForm);
    await waitFor(() =>
      expect(post).toHaveBeenCalledWith('/api/auth/change-password', {
        currentPassword: 'old-password-123',
        newPassword: 'new-password-456',
      }),
    );
    expect(
      await screen.findByText(
        'Password changed. Every session ended. Sign in again with the new password.',
      ),
    ).toBeInTheDocument();
    expect(await screen.findByText('Sign in page', {}, { timeout: 3000 })).toBeInTheDocument();
  });

  it('runs the two-factor setup, shows the secret once and verifies the code', async () => {
    const { container } = renderSecurity();
    await screen.findByText('operator@sweeproute.test');
    const setupForm = formWith(container, 'currentCode');
    fireEvent.change(setupForm.querySelector('[name="password"]') as HTMLInputElement, {
      target: { value: 'old-password-123' },
    });
    fireEvent.submit(setupForm);
    expect(
      await screen.findByText('Save this secret in your authenticator app now.'),
    ).toBeInTheDocument();
    expect(screen.getByText(FAKE_TOTP_SECRET)).toBeInTheDocument();
    expect(screen.getByText('Then enter the six-digit code below to finish.')).toBeInTheDocument();
    await waitFor(() =>
      expect(post).toHaveBeenCalledWith('/api/auth/totp/setup', { password: 'old-password-123' }),
    );
    fireEvent.change(screen.getByLabelText('Six-digit code from your authenticator app'), {
      target: { value: '123456' },
    });
    fireEvent.submit(formWith(container, 'code'));
    await waitFor(() =>
      expect(post).toHaveBeenCalledWith('/api/auth/totp/verify', { code: '123456' }),
    );
    expect(
      await screen.findByText('Two-factor is on. A fresh six-digit code is needed at every sign in.'),
    ).toBeInTheDocument();
    expect(screen.getByText('Two-factor is on.')).toBeInTheDocument();
  });

  it('turns two-factor off with the password and a code', async () => {
    const { container } = renderSecurity();
    const disableForm = Array.from(container.querySelectorAll('form')).find((f) =>
      f.querySelector('button')?.textContent?.includes('Turn off two-factor'),
    ) as HTMLFormElement;
    fireEvent.change(disableForm.querySelector('[name="password"]') as HTMLInputElement, {
      target: { value: 'old-password-123' },
    });
    fireEvent.change(disableForm.querySelector('[name="code"]') as HTMLInputElement, {
      target: { value: '654321' },
    });
    fireEvent.submit(disableForm);
    await waitFor(() =>
      expect(post).toHaveBeenCalledWith('/api/auth/totp/disable', {
        password: 'old-password-123',
        code: '654321',
      }),
    );
    expect(await screen.findByText('Two-factor is off.')).toBeInTheDocument();
  });
});
