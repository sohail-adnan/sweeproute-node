import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { beforeEach, describe, expect, it, vi, type Mock } from 'vitest';
import { ApiError, api } from '../lib/api/client';
import { SetupPage } from './setup-page';

// The page is tested through the one API client, mocked at the module
// boundary (DESIGN section 6): the wire calls are asserted, the
// rendered behaviour is the retired form's, verbatim.
vi.mock('../lib/api/client', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../lib/api/client')>();
  return { ...actual, api: { get: vi.fn(), post: vi.fn() } };
});

const get = api.get as unknown as Mock;
const post = api.post as unknown as Mock;

function renderSetup() {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={queryClient}>
      <MemoryRouter initialEntries={['/setup']}>
        <Routes>
          <Route path="/setup" element={<SetupPage />} />
          <Route path="/login" element={<p>Login screen</p>} />
          <Route path="/" element={<p>Dashboard screen</p>} />
        </Routes>
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

function fillRequired() {
  fireEvent.change(screen.getByLabelText('Setup token from the server'), { target: { value: 'token-123' } });
  fireEvent.change(screen.getByLabelText('Business name'), { target: { value: 'Acme Payments' } });
  fireEvent.change(screen.getByLabelText('Email'), { target: { value: 'operator@example.com' } });
  fireEvent.change(screen.getByLabelText('Password, at least 12 characters'), {
    target: { value: 'a-long-password' },
  });
}

beforeEach(() => {
  vi.clearAllMocks();
  get.mockResolvedValue({ initialized: false, requiresSetupToken: true, user: null, canRefresh: false });
});

describe('SetupPage', () => {
  it('renders the retired form: every field, the three modes in order', async () => {
    renderSetup();
    expect(await screen.findByLabelText('Setup token from the server')).toBeInTheDocument();
    expect(screen.getByLabelText('Business name')).toHaveAttribute('placeholder', 'Acme Payments');
    const mode = screen.getByLabelText('How will you use this node?') as HTMLSelectElement;
    expect(Array.from(mode.options).map((o) => o.value)).toEqual(['hybrid', 'operator', 'merchant']);
    expect(Array.from(mode.options).map((o) => o.textContent)).toEqual([
      'Operator and merchant together',
      'Operator with sub-merchants',
      'Merchant only',
    ]);
    expect(mode.value).toBe('hybrid');
    expect(screen.getByLabelText('Operator fee wallet, optional')).toHaveAttribute('placeholder', '0x wallet address');
    const password = screen.getByLabelText('Password, at least 12 characters');
    expect(password).toHaveAttribute('minlength', '12');
    expect(screen.getByRole('button', { name: 'Create account' })).toBeInTheDocument();
  });

  it('leaves an empty fee-wallet box out of the request and enters the dashboard', async () => {
    post.mockResolvedValue({ tenant: { name: 'Acme Payments', mode: 'hybrid' } });
    const { container } = renderSetup();
    await screen.findByLabelText('Business name');
    fillRequired();
    fireEvent.submit(container.querySelector('form') as HTMLFormElement);
    await waitFor(() => expect(post).toHaveBeenCalledTimes(1));
    expect(post).toHaveBeenCalledWith('/api/auth/setup', {
      setupToken: 'token-123',
      tenantName: 'Acme Payments',
      mode: 'hybrid',
      email: 'operator@example.com',
      password: 'a-long-password',
    });
    expect(await screen.findByText('Dashboard screen')).toBeInTheDocument();
  });

  it('sends the fee wallet when one is typed', async () => {
    post.mockResolvedValue({ tenant: { name: 'Acme Payments', mode: 'hybrid' } });
    const { container } = renderSetup();
    await screen.findByLabelText('Business name');
    fillRequired();
    fireEvent.change(screen.getByLabelText('Operator fee wallet, optional'), {
      target: { value: '0x1111111111111111111111111111111111111111' },
    });
    fireEvent.submit(container.querySelector('form') as HTMLFormElement);
    await waitFor(() => expect(post).toHaveBeenCalledTimes(1));
    expect(post).toHaveBeenCalledWith('/api/auth/setup', {
      setupToken: 'token-123',
      tenantName: 'Acme Payments',
      mode: 'hybrid',
      operatorCollector: '0x1111111111111111111111111111111111111111',
      email: 'operator@example.com',
      password: 'a-long-password',
    });
  });

  it('shows the server message when setup is refused', async () => {
    post.mockRejectedValue(new ApiError('invalid setup token', 403));
    const { container } = renderSetup();
    await screen.findByLabelText('Business name');
    fillRequired();
    fireEvent.submit(container.querySelector('form') as HTMLFormElement);
    expect(await screen.findByText('invalid setup token')).toBeInTheDocument();
  });

  it('sends an initialized node to Login', async () => {
    get.mockResolvedValue({ initialized: true, requiresSetupToken: false, user: null, canRefresh: false });
    renderSetup();
    expect(await screen.findByText('Login screen')).toBeInTheDocument();
  });

  it('sends a live session straight to the dashboard', async () => {
    get.mockResolvedValue({
      initialized: true,
      requiresSetupToken: false,
      user: { email: 'operator@example.com', role: 'root' },
      canRefresh: false,
    });
    renderSetup();
    expect(await screen.findByText('Dashboard screen')).toBeInTheDocument();
  });
});
