import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { fireEvent, render, screen } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { beforeEach, describe, expect, it, vi, type Mock } from 'vitest';
import { api } from '../lib/api/client';
import { PayoutDetailPage } from './payout-detail-page';

vi.mock('../lib/api/client', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../lib/api/client')>();
  return { ...actual, api: { get: vi.fn(), post: vi.fn(), put: vi.fn() } };
});

const get = api.get as unknown as Mock;
const post = api.post as unknown as Mock;

const PERMISSIONS = [
  { resource: 'project', action: 'read' },
  { resource: 'payout', action: 'read' },
  { resource: 'payout', action: 'update' },
  { resource: 'payout', action: 'approve' },
];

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

const PAYOUT_APPROVED = {
  ...PAYOUT_DRAFT,
  approverUserId: 'u-2',
  status: 'approved',
  approvedAt: '2026-12-30T10:05:00Z',
  updatedAt: '2026-12-30T10:05:00Z',
};

let currentPayout: {
  id: string;
  tenantId: string;
  projectId: string;
  chainId: number;
  tokenAddress: string;
  tokenSymbol: string;
  tokenDecimals: number;
  amount: string;
  recipientAddress: string;
  recipientChecksum: string;
  makerUserId: string;
  approverUserId: string | null;
  status: string;
  idempotencyKey: string;
  txHash: string | null;
  createdAt: string;
  approvedAt: string | null;
  updatedAt: string;
} = PAYOUT_DRAFT;

function renderDetail(initialEntry = '/payouts/po-1?projectId=p1') {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  });
  return render(
    <QueryClientProvider client={client}>
      <MemoryRouter initialEntries={[initialEntry]}>
        <Routes>
          <Route path="/payouts/:id" element={<PayoutDetailPage />} />
        </Routes>
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

beforeEach(() => {
  currentPayout = PAYOUT_DRAFT;
  get.mockReset();
  post.mockReset();
  get.mockImplementation((path: string) => {
    if (path === '/api/rbac/me') return Promise.resolve({ role: 'operator_admin', permissions: PERMISSIONS });
    if (path === '/api/payouts/po-1?projectId=p1') return Promise.resolve(currentPayout);
    return Promise.reject(new Error(`unexpected GET ${path}`));
  });
});

describe('PayoutDetailPage', () => {
  it('runs the OTP -> approve -> submit refusal lifecycle without faking submission', async () => {
    post.mockImplementation((path: string) => {
      if (path === '/api/payouts/po-1/otp') {
        return Promise.resolve({
          payoutId: 'po-1',
          otpCode: '123456',
          expiresAt: '2026-12-30T10:10:00Z',
          delivery: 'dev-mode response (testnet only)',
        });
      }
      if (path === '/api/payouts/po-1/approve') {
        currentPayout = PAYOUT_APPROVED;
        return Promise.resolve(PAYOUT_APPROVED);
      }
      if (path === '/api/payouts/po-1/submit') {
        return Promise.reject(
          new Error('not submitted: no chain submitter is wired in this packet; txHash stays null'),
        );
      }
      return Promise.reject(new Error(`unexpected POST ${path}`));
    });

    renderDetail();

    expect(await screen.findByText('2.50 USDC')).toBeTruthy();
    expect(screen.getByText('Draft')).toBeTruthy();

    fireEvent.click(screen.getByRole('button', { name: 'Issue one-time code' }));
    expect(await screen.findByText('Dev/testnet one-time code: 123456')).toBeTruthy();
    expect(post).toHaveBeenCalledWith('/api/payouts/po-1/otp', { projectId: 'p1' });

    fireEvent.click(screen.getByRole('button', { name: 'Approve payout' }));
    expect(await screen.findByText('Payout approved.')).toBeTruthy();
    expect(post).toHaveBeenCalledWith('/api/payouts/po-1/approve', { projectId: 'p1', otpCode: '123456' });
    expect(await screen.findByText('Approved', { selector: 'span' })).toBeTruthy();

    fireEvent.click(screen.getByRole('button', { name: 'Submit payout' }));
    expect(
      await screen.findByText(/not submitted: no chain submitter is wired in this packet; txHash stays null/),
    ).toBeTruthy();
  });
});
