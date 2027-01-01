import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { render, screen } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi, type Mock } from 'vitest';
import { ApiError, api } from '../lib/api/client';
import { CloudSecretsPage } from './cloud-secrets-page';

vi.mock('../lib/api/client', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../lib/api/client')>();
  return { ...actual, api: { get: vi.fn(), post: vi.fn(), put: vi.fn(), delete: vi.fn() } };
});

const get = api.get as unknown as Mock;

const FINGERPRINT = 'a94a8fe5ccb19ba61c4c0873d391e987982fbbd3d8e2f1c4e5a6b7c8d9e0f1a2';

function renderPage() {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={queryClient}>
      <CloudSecretsPage />
    </QueryClientProvider>,
  );
}

beforeEach(() => {
  vi.clearAllMocks();
  get.mockImplementation((path: string) => {
    if (path === '/admin/credential-health') {
      // The wire shape from the deployed cloud Worker's
      // list_secret_health: rows carry a fingerprint field, which
      // the screen must never render.
      return Promise.resolve({
        credentialHealth: [
          {
            operatorId: 'op-1',
            operatorName: 'Proof Operator',
            name: 'API_AUTH_TOKEN',
            fingerprint: FINGERPRINT,
            status: 'ok',
            expiresAt: null,
            reportedAt: 1767000000,
          },
          {
            operatorId: 'op-1',
            operatorName: 'Proof Operator',
            name: 'RELAYER_AUTH_TOKEN',
            fingerprint: FINGERPRINT,
            status: 'expiring',
            expiresAt: 1769600000,
            reportedAt: 1767000000,
          },
          {
            operatorId: 'op-2',
            operatorName: 'Second Operator',
            name: 'WEBHOOK_SECRET',
            fingerprint: FINGERPRINT,
            status: 'missing',
            expiresAt: null,
            reportedAt: 1767000000,
          },
        ],
      });
    }
    return Promise.reject(new Error('unexpected ' + path));
  });
});

describe('CloudSecretsPage (story C6)', () => {
  it('renders secret names with their health states, expiry and report times', async () => {
    renderPage();
    expect(await screen.findByText('API_AUTH_TOKEN')).toBeInTheDocument();
    expect(screen.getByText('Healthy')).toBeInTheDocument();
    expect(screen.getByText('RELAYER_AUTH_TOKEN')).toBeInTheDocument();
    expect(screen.getByText('Expiring soon')).toBeInTheDocument();
    expect(screen.getByText('WEBHOOK_SECRET')).toBeInTheDocument();
    expect(screen.getByText('Missing')).toBeInTheDocument();
    expect(screen.getAllByText('Operator Proof Operator')).toHaveLength(2);
    expect(screen.getByText('Operator Second Operator')).toBeInTheDocument();
    expect(screen.getByText('Expires at 2026-01-28T11:33:20.000Z')).toBeInTheDocument();
    expect(screen.getAllByText('No expiry reported')).toHaveLength(2);
    expect(screen.getAllByText(/Last reported at/)).toHaveLength(3);
    expect(get).toHaveBeenCalledWith('/admin/credential-health');
  });

  it('says plainly that the platform store is write-only and values are never shown', async () => {
    renderPage();
    await screen.findByText('API_AUTH_TOKEN');
    expect(screen.getByText(/write-only/)).toBeInTheDocument();
    expect(screen.getByText(/never a value, never a masked value/)).toBeInTheDocument();
    expect(screen.getByText(/records no rotation time/)).toBeInTheDocument();
  });

  it('never renders a value or a fingerprint, even when the payload carries one', async () => {
    const { container } = renderPage();
    await screen.findByText('API_AUTH_TOKEN');
    expect(container.textContent).not.toContain(FINGERPRINT);
    expect(container.querySelector('input')).toBeNull();
  });

  it('shows the empty state when no node has reported yet', async () => {
    get.mockResolvedValue({ credentialHealth: [] });
    renderPage();
    expect(await screen.findByText(/No operator node has reported/)).toBeInTheDocument();
  });

  it('shows a refused read with the server’s own message', async () => {
    get.mockRejectedValue(new ApiError('admin credential invalid', 401));
    renderPage();
    expect(await screen.findByRole('alert')).toHaveTextContent('admin credential invalid');
    expect(screen.queryByText('Healthy')).not.toBeInTheDocument();
  });
});
