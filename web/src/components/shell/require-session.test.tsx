import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { beforeEach, describe, expect, it, vi, type Mock } from 'vitest';
import { api } from '../../lib/api/client';
import { RequireSession } from './require-session';

// The boot gate is tested through the one API client, mocked at the
// module boundary: each branch of the retired boot() sequence —
// session user, one refresh exchange, Setup before Login on a fresh
// node, Login as the failure fallback — is pinned here.
vi.mock('../../lib/api/client', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../../lib/api/client')>();
  return { ...actual, api: { get: vi.fn(), post: vi.fn() } };
});

const get = api.get as unknown as Mock;
const post = api.post as unknown as Mock;

function renderGate() {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={queryClient}>
      <MemoryRouter initialEntries={['/']}>
        <Routes>
          <Route
            path="/"
            element={
              <RequireSession>
                <p>Shell screen</p>
              </RequireSession>
            }
          />
          <Route path="/login" element={<p>Login screen</p>} />
          <Route path="/setup" element={<p>Setup screen</p>} />
        </Routes>
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

beforeEach(() => {
  vi.clearAllMocks();
});

describe('RequireSession', () => {
  it('renders the shell when setup-status reports a session user', async () => {
    get.mockResolvedValue({
      initialized: true,
      requiresSetupToken: false,
      user: { email: 'operator@example.com', role: 'root' },
      canRefresh: false,
    });
    renderGate();
    expect(await screen.findByText('Shell screen')).toBeInTheDocument();
    expect(post).not.toHaveBeenCalled();
  });

  it('sends an initialized node with no session to Login', async () => {
    get.mockResolvedValue({ initialized: true, requiresSetupToken: false, user: null, canRefresh: false });
    renderGate();
    expect(await screen.findByText('Login screen')).toBeInTheDocument();
  });

  it('sends a fresh node to Setup', async () => {
    get.mockResolvedValue({ initialized: false, requiresSetupToken: true, user: null, canRefresh: false });
    renderGate();
    expect(await screen.findByText('Setup screen')).toBeInTheDocument();
  });

  it('exchanges a presented refresh cookie once, then renders the shell', async () => {
    get
      .mockResolvedValueOnce({ initialized: true, requiresSetupToken: false, user: null, canRefresh: true })
      .mockResolvedValue({
        initialized: true,
        requiresSetupToken: false,
        user: { email: 'operator@example.com', role: 'root' },
        canRefresh: true,
      });
    post.mockResolvedValue({ user: { email: 'operator@example.com', role: 'root' } });
    renderGate();
    expect(await screen.findByText('Shell screen')).toBeInTheDocument();
    await waitFor(() => expect(post).toHaveBeenCalledTimes(1));
    expect(post).toHaveBeenCalledWith('/api/auth/refresh');
  });

  it('falls back to Login when the boot probe fails', async () => {
    get.mockRejectedValue(new Error('node not answering'));
    renderGate();
    expect(await screen.findByText('Login screen')).toBeInTheDocument();
  });
});
