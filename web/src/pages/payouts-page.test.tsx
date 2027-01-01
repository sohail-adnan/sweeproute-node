import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { fireEvent, render, screen } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { beforeEach, describe, expect, it, vi, type Mock } from 'vitest';
import { api } from '../lib/api/client';
import { PayoutsPage } from './payouts-page';

vi.mock('../lib/api/client', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../lib/api/client')>();
  return { ...actual, api: { get: vi.fn(), post: vi.fn(), put: vi.fn() } };
});

const get = api.get as unknown as Mock;
const post = api.post as unknown as Mock;

const PAYOUT_PERMISSIONS = [
  { resource: 'project', action: 'read' },
  { resource: 'payout', action: 'read' },
  { resource: 'payout', action: 'create' },
];

let grantedPermissions = PAYOUT_PERMISSIONS;

const PAYOUT_DRAFT = {
  id: 'po-1',
  tenantId: 't-1',
  projectId: 'p1',
  chainId: 84532,
  tokenAddress: '0x036cbd53842c5426634e7929541ec2318f3dcf7e',
  tokenSymbol: 'USDC',
  tokenDecimals: 6,
  amount: '2500000',
  recipientAddress: '0x4444444444444444444444444444444444444444',
  recipientChecksum: '0x4444444444444444444444444444444444444444',
  makerUserId: 'u-1',
  approverUserId: null,
  status: 'draft',
  idempotencyKey: 'key-1',
  txHash: null,
  createdAt: '2026-12-30T10:00:00Z',
  approvedAt: null,
  updatedAt: '2026-12-30T10:00:00Z',
};

function renderPage() {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  });
  return render(
    <QueryClientProvider client={client}>
      <MemoryRouter>
        <PayoutsPage />
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

beforeEach(() => {
  grantedPermissions = PAYOUT_PERMISSIONS;
  get.mockReset();
  post.mockReset();
  get.mockImplementation((path: string) => {
    if (path === '/api/rbac/me') return Promise.resolve({ role: 'operator_admin', permissions: grantedPermissions });
    if (path === '/api/projects') {
      return Promise.resolve({
        projects: [{ id: 'p1', name: 'Acme Store', recipientAddress: '0x4444', disabledAt: null }],
      });
    }
    if (path === '/api/payouts?projectId=p1') {
      return Promise.resolve({ payouts: [PAYOUT_DRAFT], count: 1 });
    }
    return Promise.reject(new Error(`unexpected GET ${path}`));
  });
});

describe('PayoutsPage', () => {
  it('lists served payouts and creates a draft payout with the exact backend body', async () => {
    post.mockResolvedValueOnce({ ...PAYOUT_DRAFT, id: 'po-2', idempotencyKey: 'key-2' });
    renderPage();

    expect(await screen.findByText('2.50 USDC · Base Sepolia testnet', undefined, { timeout: 4000 })).toBeTruthy();
    expect(screen.getByText('Draft')).toBeTruthy();

    fireEvent.change(screen.getByLabelText('Token contract address'), {
      target: { value: '0x036cbd53842c5426634e7929541ec2318f3dcf7e' },
    });
    fireEvent.change(screen.getByLabelText('Token symbol'), { target: { value: 'USDC' } });
    fireEvent.change(screen.getByLabelText('Token decimals'), { target: { value: '6' } });
    fireEvent.change(screen.getByLabelText('Amount (minor units)'), { target: { value: '2500000' } });
    fireEvent.change(screen.getByLabelText('Recipient address'), {
      target: { value: '0x4444444444444444444444444444444444444444' },
    });
    fireEvent.change(screen.getByLabelText('Idempotency key'), { target: { value: 'key-2' } });
    fireEvent.click(screen.getByRole('button', { name: 'Create draft payout' }));

    expect(await screen.findByText('Draft payout po-2 created.')).toBeTruthy();
    expect(post).toHaveBeenCalledWith('/api/payouts', {
      projectId: 'p1',
      chainId: 84532,
      tokenAddress: '0x036cbd53842c5426634e7929541ec2318f3dcf7e',
      tokenSymbol: 'USDC',
      tokenDecimals: 6,
      amount: '2500000',
      recipientAddress: '0x4444444444444444444444444444444444444444',
      idempotencyKey: 'key-2',
    });
  });

  it('respects Casbin permissions and hides payouts/create when denied', async () => {
    grantedPermissions = [{ resource: 'project', action: 'read' }];
    renderPage();

    expect(await screen.findByText('Missing Casbin grant: payout read.')).toBeTruthy();
    expect(screen.getByText('Missing Casbin grant: payout create.')).toBeTruthy();
  });
});
