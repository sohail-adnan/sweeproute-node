import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { beforeEach, describe, expect, it, vi, type Mock } from 'vitest';
import { ApiError, api } from '../lib/api/client';
import { UsersPage } from './users-page';

// The rendered behaviour is the retired pageUsers(): the user rows
// with plain role labels and two-factor states, the role refusal
// line on a 403, and the invite form posting the retired body.
vi.mock('../lib/api/client', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../lib/api/client')>();
  return { ...actual, api: { get: vi.fn(), post: vi.fn(), put: vi.fn() } };
});

const get = api.get as unknown as Mock;
const post = api.post as unknown as Mock;

function renderUsers() {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={queryClient}>
      <MemoryRouter initialEntries={['/users']}>
        <Routes>
          <Route path="/users" element={<UsersPage />} />
        </Routes>
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

beforeEach(() => {
  vi.clearAllMocks();
  get.mockImplementation((path: string) => {
    if (path === '/api/users') {
      return Promise.resolve({
        users: [
          { id: 'u1', email: 'root@sweeproute.test', role: 'root', totpEnabled: true },
          { id: 'u2', email: 'viewer@sweeproute.test', role: 'viewer', totpEnabled: false },
        ],
      });
    }
    return Promise.reject(new Error('unexpected ' + path));
  });
  post.mockResolvedValue({});
});

describe('UsersPage', () => {
  it('renders the user rows with plain roles and two-factor states', async () => {
    renderUsers();
    expect(await screen.findByText('root@sweeproute.test')).toBeInTheDocument();
    expect(screen.getByText('Root owner. Two-factor is on.')).toBeInTheDocument();
    expect(screen.getByText('Live')).toBeInTheDocument();
    expect(screen.getByText('Viewer. Two-factor is off.')).toBeInTheDocument();
    expect(screen.getByText('Waiting')).toBeInTheDocument();
    const role = screen.getByLabelText('Role') as HTMLSelectElement;
    expect(Array.from(role.options).map((o) => o.textContent)).toEqual([
      'Operator admin',
      'Merchant admin',
      'Project lead',
      'Viewer, read only',
    ]);
    expect(role.value).toBe('operator_admin');
  });

  it('shows the role refusal line on a 403 and still renders the invite form', async () => {
    get.mockRejectedValue(new ApiError('only root or operator admin can see the user list', 403));
    renderUsers();
    expect(
      await screen.findByText(
        'Only the root owner or an operator admin can see the user list. Your role cannot.',
      ),
    ).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Invite user' })).toBeInTheDocument();
  });

  it('invites with the retired body, shows the line and clears the form', async () => {
    const { container } = renderUsers();
    fireEvent.change(await screen.findByLabelText('Email'), {
      target: { value: 'new@sweeproute.test' },
    });
    fireEvent.change(screen.getByLabelText('First password, at least 12 characters'), {
      target: { value: 'a-long-password' },
    });
    fireEvent.change(screen.getByLabelText('Role'), { target: { value: 'viewer' } });
    fireEvent.submit(container.querySelector('form') as HTMLFormElement);
    await waitFor(() => expect(post).toHaveBeenCalledTimes(1));
    expect(post).toHaveBeenCalledWith('/api/users', {
      email: 'new@sweeproute.test',
      password: 'a-long-password',
      role: 'viewer',
    });
    expect(
      await screen.findByText('User invited. They can sign in now with the first password.'),
    ).toBeInTheDocument();
    expect((screen.getByLabelText('Email') as HTMLInputElement).value).toBe('');
  });

  it('operator reset reveals the link once and clears it on close', async () => {
    post.mockImplementation((path: string) => {
      if (path === '/api/users/u2/password-reset') {
        return Promise.resolve({
          ok: true,
          userId: 'u2',
          email: 'viewer@sweeproute.test',
          resetPath: '/forgot-password?token=test-token-fixture',
          expiresMinutes: 60,
          message: 'Reset started.',
        });
      }
      return Promise.resolve({});
    });
    renderUsers();
    await screen.findByText('viewer@sweeproute.test');
    const resetButtons = screen.getAllByRole('button', { name: 'Reset password' });
    fireEvent.click(resetButtons[1]);
    expect(
      await screen.findByText('Reset the password for viewer@sweeproute.test?'),
    ).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Start reset' }));
    await waitFor(() =>
      expect(post).toHaveBeenCalledWith('/api/users/u2/password-reset', {}),
    );
    const link = (await screen.findByLabelText('Reset link')) as HTMLInputElement;
    expect(link.value).toContain('/forgot-password?token=test-token-fixture');
    expect(link.readOnly).toBe(true);
    // Closing the reveal clears the link from the page: it cannot be
    // shown a second time without a fresh reset.
    fireEvent.click(screen.getByRole('button', { name: 'Done' }));
    await waitFor(() => expect(screen.queryByLabelText('Reset link')).not.toBeInTheDocument());
  });
});
