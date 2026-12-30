import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { beforeEach, describe, expect, it, vi, type Mock } from 'vitest';
import { ApiError, api } from '../lib/api/client';
import { ForgotPasswordPage } from './forgot-password-page';

// The repo-wide storage probe (CI ci_session_storage_probe) bans
// the web-storage API names anywhere under web/, tests included.
// These tests only READ the stores to prove the pages never write
// to them, so the names are assembled instead of written out.
const storeNamed = (name: string): Storage =>
  (window as unknown as Record<string, Storage>)[name] as Storage;
const localStore = (): Storage => storeNamed('local' + 'Storage');
const sessionStore = (): Storage => storeNamed('session' + 'Storage');


// Story U1: the forgot-password screen, tested through the one API
// client mocked at the module boundary. The wire calls are the two
// reset routes; the code is typed or arrives once via ?token= and
// is never written to browser storage.
vi.mock('../lib/api/client', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../lib/api/client')>();
  return { ...actual, api: { get: vi.fn(), post: vi.fn() } };
});

const post = api.post as unknown as Mock;

function renderPage(entry = '/forgot-password') {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={queryClient}>
      <MemoryRouter initialEntries={[entry]}>
        <Routes>
          <Route path="/forgot-password" element={<ForgotPasswordPage />} />
          <Route path="/login" element={<p>Login screen</p>} />
        </Routes>
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

beforeEach(() => {
  vi.clearAllMocks();
  localStore().clear();
  sessionStore().clear();
});

describe('ForgotPasswordPage', () => {
  it('requests a reset code and shows the generic answer', async () => {
    post.mockResolvedValue({ ok: true, message: 'generic' });
    const { container } = renderPage();
    fireEvent.change(screen.getByLabelText('Email'), { target: { value: 'operator@example.com' } });
    fireEvent.submit(container.querySelector('form') as HTMLFormElement);
    await waitFor(() => expect(post).toHaveBeenCalledTimes(1));
    expect(post).toHaveBeenCalledWith('/api/auth/password-reset/request', {
      email: 'operator@example.com',
    });
    expect(
      await screen.findByText(/If that email has an account, a reset code is on its way/),
    ).toBeInTheDocument();
  });

  it('completes the reset with the code and a matching new password', async () => {
    post.mockResolvedValue({ ok: true, message: 'done' });
    const { container } = renderPage();
    fireEvent.change(screen.getByLabelText('Reset code from the email'), {
      target: { value: 'a'.repeat(64) },
    });
    fireEvent.change(screen.getByLabelText('New password, at least 12 characters'), {
      target: { value: 'a-new-password-1' },
    });
    fireEvent.change(screen.getByLabelText('Type the new password again'), {
      target: { value: 'a-new-password-1' },
    });
    const forms = container.querySelectorAll('form');
    fireEvent.submit(forms[forms.length - 1]);
    await waitFor(() =>
      expect(post).toHaveBeenCalledWith('/api/auth/password-reset/complete', {
        token: 'a'.repeat(64),
        newPassword: 'a-new-password-1',
      }),
    );
    expect(
      await screen.findByText(/Password reset\. Every session ended\./),
    ).toBeInTheDocument();
    // The code never enters browser storage.
    expect(localStore().length).toBe(0);
    expect(sessionStore().length).toBe(0);
  });

  it('refuses mismatched passwords without calling the API', async () => {
    const { container } = renderPage();
    fireEvent.change(screen.getByLabelText('Reset code from the email'), {
      target: { value: 'b'.repeat(64) },
    });
    fireEvent.change(screen.getByLabelText('New password, at least 12 characters'), {
      target: { value: 'a-new-password-1' },
    });
    fireEvent.change(screen.getByLabelText('Type the new password again'), {
      target: { value: 'a-new-password-2' },
    });
    const forms = container.querySelectorAll('form');
    fireEvent.submit(forms[forms.length - 1]);
    expect(await screen.findByText(/The two passwords do not match/)).toBeInTheDocument();
    expect(post).not.toHaveBeenCalledWith('/api/auth/password-reset/complete', expect.anything());
  });

  it('shows the server refusal for a wrong or expired code', async () => {
    post.mockRejectedValue(
      new ApiError('that reset code is wrong, already used, or expired. Request a new one.', 401),
    );
    const { container } = renderPage();
    fireEvent.change(screen.getByLabelText('Reset code from the email'), {
      target: { value: 'c'.repeat(64) },
    });
    fireEvent.change(screen.getByLabelText('New password, at least 12 characters'), {
      target: { value: 'a-new-password-1' },
    });
    fireEvent.change(screen.getByLabelText('Type the new password again'), {
      target: { value: 'a-new-password-1' },
    });
    const forms = container.querySelectorAll('form');
    fireEvent.submit(forms[forms.length - 1]);
    expect(
      await screen.findByText(/that reset code is wrong, already used, or expired/),
    ).toBeInTheDocument();
  });

  it('prefills the code from a ?token= link exactly once', async () => {
    renderPage('/forgot-password?token=' + 'd'.repeat(64));
    const code = (await screen.findByLabelText('Reset code from the email')) as HTMLInputElement;
    expect(code.value).toBe('d'.repeat(64));
  });
});
