import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { beforeEach, describe, expect, it, vi, type Mock } from 'vitest';
import { ApiError, api } from '../lib/api/client';
import { LoginPage } from './login-page';

// The page is tested through the one API client, mocked at the module
// boundary (DESIGN section 6): the wire calls are asserted, the
// rendered behaviour is the retired form's, verbatim.
vi.mock('../lib/api/client', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../lib/api/client')>();
  return { ...actual, api: { get: vi.fn(), post: vi.fn() } };
});

const get = api.get as unknown as Mock;
const post = api.post as unknown as Mock;

function renderLogin(entry = '/login') {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={queryClient}>
      <MemoryRouter initialEntries={[entry]}>
        <Routes>
          <Route path="/login" element={<LoginPage />} />
          <Route path="/setup" element={<p>Setup screen</p>} />
          <Route path="/" element={<p>Dashboard screen</p>} />
          <Route path="/invoices" element={<p>Invoices screen</p>} />
          <Route path="/forgot-password" element={<p>Forgot password screen</p>} />
        </Routes>
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

function fillAndSubmit(container: HTMLElement, totp?: string) {
  fireEvent.change(screen.getByLabelText('Email'), { target: { value: 'operator@example.com' } });
  fireEvent.change(screen.getByLabelText('Password'), { target: { value: 'a-long-password' } });
  if (totp !== undefined) {
    fireEvent.change(screen.getByLabelText('Two-factor code, if enabled'), { target: { value: totp } });
  }
  fireEvent.submit(container.querySelector('form') as HTMLFormElement);
}

beforeEach(() => {
  vi.clearAllMocks();
  get.mockResolvedValue({ initialized: true, requiresSetupToken: false, user: null, canRefresh: false });
});

describe('LoginPage', () => {
  it('renders the retired form: fields, two-factor box, submit and the forgot-password link', async () => {
    renderLogin();
    expect(await screen.findByLabelText('Email')).toBeInTheDocument();
    expect(screen.getByLabelText('Password')).toBeInTheDocument();
    const totp = screen.getByLabelText('Two-factor code, if enabled');
    expect(totp).toHaveAttribute('maxlength', '6');
    expect(totp).toHaveAttribute('autocomplete', 'one-time-code');
    expect(screen.getByRole('button', { name: 'Sign in securely' })).toBeInTheDocument();
    // Story U1: the reset flow exists now, so the old no-reset note
    // is replaced by a working link to the forgot-password screen.
    expect(screen.getByRole('link', { name: /Forgot your password/ })).toHaveAttribute(
      'href',
      '/forgot-password',
    );
    expect(screen.queryByText(/There is no email reset yet/)).not.toBeInTheDocument();
  });

  it('returns to the intended page after sign-in when ?next= names one', async () => {
    post.mockResolvedValue({ user: { email: 'operator@example.com', role: 'root' } });
    const { container } = renderLogin('/login?next=%2Finvoices');
    await screen.findByLabelText('Email');
    fillAndSubmit(container);
    expect(await screen.findByText('Invoices screen')).toBeInTheDocument();
  });

  it('never honours an off-site ?next= target', async () => {
    post.mockResolvedValue({ user: { email: 'operator@example.com', role: 'root' } });
    const { container } = renderLogin('/login?next=https%3A%2F%2Fevil.example%2F');
    await screen.findByLabelText('Email');
    fillAndSubmit(container);
    expect(await screen.findByText('Dashboard screen')).toBeInTheDocument();
  });

  it('explains a session expiry when ?reason=expired is present', async () => {
    renderLogin('/login?reason=expired');
    expect(
      await screen.findByText('Your session ended. Sign in again to go back to where you were.'),
    ).toBeInTheDocument();
  });

  it('leaves an empty two-factor box out of the request and signs in', async () => {
    post.mockResolvedValue({ user: { email: 'operator@example.com', role: 'root' } });
    const { container } = renderLogin();
    await screen.findByLabelText('Email');
    fillAndSubmit(container);
    await waitFor(() => expect(post).toHaveBeenCalledTimes(1));
    expect(post).toHaveBeenCalledWith('/api/auth/login', {
      email: 'operator@example.com',
      password: 'a-long-password',
    });
    expect(await screen.findByText('Dashboard screen')).toBeInTheDocument();
  });

  it('sends the two-factor code when one is typed', async () => {
    post.mockResolvedValue({ user: { email: 'operator@example.com', role: 'root' } });
    const { container } = renderLogin();
    await screen.findByLabelText('Email');
    fillAndSubmit(container, '123456');
    await waitFor(() => expect(post).toHaveBeenCalledTimes(1));
    expect(post).toHaveBeenCalledWith('/api/auth/login', {
      email: 'operator@example.com',
      password: 'a-long-password',
      totpCode: '123456',
    });
  });

  it('answers a 401 with the one plain-English line, not the server code', async () => {
    post.mockRejectedValue(new ApiError('invalid credentials', 401));
    const { container } = renderLogin();
    await screen.findByLabelText('Email');
    fillAndSubmit(container);
    expect(
      await screen.findByText('Email, password or two-factor code is wrong. Check them and try again.'),
    ).toBeInTheDocument();
  });

  it('shows the server message for any other failure', async () => {
    post.mockRejectedValue(new ApiError('too many attempts', 429));
    const { container } = renderLogin();
    await screen.findByLabelText('Email');
    fillAndSubmit(container);
    expect(await screen.findByText('too many attempts')).toBeInTheDocument();
  });

  it('sends a node that is not initialized to Setup first', async () => {
    get.mockResolvedValue({ initialized: false, requiresSetupToken: true, user: null, canRefresh: false });
    renderLogin();
    expect(await screen.findByText('Setup screen')).toBeInTheDocument();
  });

  it('sends a live session straight to the dashboard', async () => {
    get.mockResolvedValue({
      initialized: true,
      requiresSetupToken: false,
      user: { email: 'operator@example.com', role: 'root' },
      canRefresh: false,
    });
    renderLogin();
    expect(await screen.findByText('Dashboard screen')).toBeInTheDocument();
  });
});
