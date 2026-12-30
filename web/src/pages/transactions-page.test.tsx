import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { render, screen } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { beforeEach, describe, expect, it, vi, type Mock } from 'vitest';
import { api } from '../lib/api/client';
import { TransactionsPage } from './transactions-page';

// The rendered behaviour is the retired pageTransactions(): rows
// with the split rail, and the paid-totals line summed from the
// saved records.
vi.mock('../lib/api/client', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../lib/api/client')>();
  return { ...actual, api: { get: vi.fn(), post: vi.fn() } };
});

const get = api.get as unknown as Mock;

const PAID = {
  id: 'pay-1',
  projectId: 'p1',
  status: 'complete',
  expectedAmount: '10000000',
  receivedAmount: '10000000',
  depositAddress: '0x2222222222222222222222222222222222222222',
  netAmount: '8700000',
  operatorFee: '200000',
  platformFee: '1100000',
  tokenDecimals: 6,
  tokenSymbol: 'USDC',
  orderId: 'inv-1001',
  chainId: 84532,
};
const SECOND_PAID = {
  ...PAID,
  id: 'pay-2',
  orderId: 'inv-1002',
  netAmount: '17400000',
  operatorFee: '400000',
  platformFee: '2200000',
};
const OPEN = { ...PAID, id: 'pay-3', orderId: 'inv-1003', status: 'pending' };

function renderTransactions() {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={queryClient}>
      <MemoryRouter initialEntries={['/transactions']}>
        <Routes>
          <Route path="/transactions" element={<TransactionsPage />} />
        </Routes>
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

beforeEach(() => {
  vi.clearAllMocks();
  get.mockImplementation((path: string) => {
    if (path === '/api/payments') return Promise.resolve({ payments: [PAID, SECOND_PAID, OPEN] });
    if (path === '/api/projects') {
      return Promise.resolve({ projects: [{ id: 'p1', name: 'Acme Store', disabledAt: null }] });
    }
    return Promise.reject(new Error('unexpected ' + path));
  });
});

describe('TransactionsPage', () => {
  it('renders rows with the split rail and the panel wording', async () => {
    renderTransactions();
    expect(await screen.findByText('Transactions and commission')).toBeInTheDocument();
    expect(
      screen.getByText(
        'Merchant, operator and platform shares come from the saved payment record. They always add up to the amount paid.',
      ),
    ).toBeInTheDocument();
    expect(screen.getAllByText('Paid 10.00 USDC').length).toBeGreaterThan(0);
    expect(screen.getByText('Order inv-1003')).toBeInTheDocument();
  });

  it('sums the paid totals from complete payments only', async () => {
    renderTransactions();
    expect(
      await screen.findByText('Paid totals: merchant 26.10, operator 0.60, platform 3.30 USDC.'),
    ).toBeInTheDocument();
  });

  it('shows the retired empty note and no totals when there are no payments', async () => {
    get.mockImplementation((path: string) => {
      if (path === '/api/payments') return Promise.resolve({ payments: [] });
      if (path === '/api/projects') return Promise.resolve({ projects: [] });
      return Promise.reject(new Error('unexpected ' + path));
    });
    renderTransactions();
    expect(
      await screen.findByText('No transactions yet. Paid invoices will show their split here.'),
    ).toBeInTheDocument();
    expect(screen.queryByText(/Paid totals:/)).not.toBeInTheDocument();
  });
});
