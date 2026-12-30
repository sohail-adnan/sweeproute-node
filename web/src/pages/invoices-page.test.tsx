import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { fireEvent, render, screen } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { beforeEach, describe, expect, it, vi, type Mock } from 'vitest';
import { api } from '../lib/api/client';
import { InvoicesPage } from './invoices-page';

// The page is tested through the one API client, mocked at the
// module boundary (DESIGN section 6): the rendered behaviour is the
// retired pageInvoices(), verbatim.
vi.mock('../lib/api/client', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../lib/api/client')>();
  return { ...actual, api: { get: vi.fn(), post: vi.fn() } };
});

const get = api.get as unknown as Mock;

const PAYMENT = {
  id: 'pay-1',
  projectId: 'p1',
  status: 'pending',
  expectedAmount: '10000000',
  receivedAmount: '0',
  depositAddress: '0x2222222222222222222222222222222222222222',
  netAmount: '8700000',
  operatorFee: '200000',
  platformFee: '1100000',
  tokenDecimals: 6,
  tokenSymbol: 'USDC',
  orderId: 'inv-1001',
  chainId: 84532,
};

function renderInvoices() {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={queryClient}>
      <MemoryRouter initialEntries={['/invoices']}>
        <Routes>
          <Route path="/invoices" element={<InvoicesPage />} />
          <Route path="/create-invoice" element={<p>Create invoice screen</p>} />
        </Routes>
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

beforeEach(() => {
  vi.clearAllMocks();
  get.mockImplementation((path: string) => {
    if (path === '/api/payments') return Promise.resolve({ payments: [PAYMENT] });
    if (path === '/api/projects') {
      return Promise.resolve({ projects: [{ id: 'p1', name: 'Acme Store', disabledAt: null }] });
    }
    return Promise.reject(new Error('unexpected ' + path));
  });
});

describe('InvoicesPage', () => {
  it('renders the retired list: panel wording, row with project name, create button', async () => {
    renderInvoices();
    expect(
      await screen.findByText('Each invoice has its own deposit address and checkout page with a QR code.'),
    ).toBeInTheDocument();
    expect(screen.getByText('Order inv-1001')).toBeInTheDocument();
    expect(
      screen.getByText('Acme Store · Base Sepolia testnet · 10.00 USDC · received 0.00'),
    ).toBeInTheDocument();
    expect(screen.getByText('Waiting')).toBeInTheDocument();
    expect(screen.queryByText('Paid 10.00 USDC')).not.toBeInTheDocument();
  });

  it('shows the retired empty note when there are no invoices', async () => {
    get.mockImplementation((path: string) => {
      if (path === '/api/payments') return Promise.resolve({ payments: [] });
      if (path === '/api/projects') return Promise.resolve({ projects: [] });
      return Promise.reject(new Error('unexpected ' + path));
    });
    renderInvoices();
    expect(await screen.findByText('No invoices yet. Create your first invoice.')).toBeInTheDocument();
  });

  it('takes the operator to Create invoice', async () => {
    renderInvoices();
    const button = await screen.findByRole('button', { name: 'Create invoice' });
    fireEvent.click(button);
    expect(await screen.findByText('Create invoice screen')).toBeInTheDocument();
  });
});
