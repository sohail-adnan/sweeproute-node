import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { beforeEach, describe, expect, it, vi, type Mock } from 'vitest';
import { ApiError, api } from '../lib/api/client';
import { CreateInvoicePage } from './create-invoice-page';

// The rendered behaviour is the retired template form: the two
// amount boxes stay in step, the submit sends the visible
// smallest-units value only when the boxes agree, and success shows
// the deposit address, the split and the checkout link.
vi.mock('../lib/api/client', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../lib/api/client')>();
  return { ...actual, api: { get: vi.fn(), post: vi.fn() } };
});

const get = api.get as unknown as Mock;
const post = api.post as unknown as Mock;

const PROJECTS = [
  { id: 'p1', name: 'Acme Store', disabledAt: null },
  { id: 'p2', name: 'Removed Store', disabledAt: '2026-12-01T00:00:00Z' },
];

function renderCreate() {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={queryClient}>
      <MemoryRouter initialEntries={['/create-invoice']}>
        <Routes>
          <Route path="/create-invoice" element={<CreateInvoicePage />} />
        </Routes>
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

beforeEach(() => {
  vi.clearAllMocks();
  get.mockImplementation((path: string) => {
    if (path === '/api/projects') return Promise.resolve({ projects: PROJECTS });
    return Promise.reject(new Error('unexpected ' + path));
  });
});

describe('CreateInvoicePage', () => {
  it('renders the retired form: active projects only, networks in the safe order', async () => {
    renderCreate();
    const project = (await screen.findByLabelText('Merchant project')) as HTMLSelectElement;
    const options = Array.from(project.options).map((o) => o.textContent);
    expect(options).toEqual(['Acme Store']);
    const chain = screen.getByLabelText('Network') as HTMLSelectElement;
    expect(Array.from(chain.options).map((o) => o.textContent)).toEqual([
      'Base Sepolia testnet (USDC)',
      'BNB Smart Chain testnet (USDT)',
      'Base mainnet (USDC)',
      'BNB Smart Chain mainnet (USDT)',
    ]);
    expect(screen.getByLabelText('Order number')).toHaveAttribute('placeholder', 'inv-1001');
    expect(screen.getByLabelText('Exact amount in smallest units')).toHaveAttribute(
      'placeholder',
      'Digits only, no decimal point',
    );
    expect(screen.getByRole('button', { name: 'Create invoice and QR code' })).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Back to invoices' })).toHaveAttribute(
      'href',
      '/invoices',
    );
    expect(screen.getByText(/The two amount boxes stay in step/)).toBeInTheDocument();
  });

  it('keeps the two amount boxes in step in both directions', async () => {
    renderCreate();
    const dollars = (await screen.findByLabelText('Amount in US dollars')) as HTMLInputElement;
    const units = screen.getByLabelText('Exact amount in smallest units') as HTMLInputElement;
    fireEvent.change(dollars, { target: { value: '10.00' } });
    expect(units.value).toBe('10000000');
    fireEvent.change(units, { target: { value: '2500000' } });
    expect(dollars.value).toBe('2.50');
  });

  it('recomputes the units when the network changes decimals', async () => {
    renderCreate();
    const dollars = (await screen.findByLabelText('Amount in US dollars')) as HTMLInputElement;
    const units = screen.getByLabelText('Exact amount in smallest units') as HTMLInputElement;
    const chain = screen.getByLabelText('Network') as HTMLSelectElement;
    fireEvent.change(dollars, { target: { value: '10.00' } });
    expect(units.value).toBe('10000000');
    fireEvent.change(chain, { target: { value: '97' } });
    expect(units.value).toBe('10000000000000000000');
  });

  it('refuses a submit when the amount boxes cannot agree', async () => {
    const { container } = renderCreate();
    const dollars = (await screen.findByLabelText('Amount in US dollars')) as HTMLInputElement;
    fireEvent.change(dollars, { target: { value: '10.0000005' } });
    const units = screen.getByLabelText('Exact amount in smallest units') as HTMLInputElement;
    expect(units.value).toBe('');
    fireEvent.submit(container.querySelector('form') as HTMLFormElement);
    expect(
      await screen.findByText(
        'Check the amount. Use a number like 10 or 10.50, and check the exact smallest-units amount matches.',
      ),
    ).toBeInTheDocument();
    expect(post).not.toHaveBeenCalled();
  });

  it('refuses a zero amount', async () => {
    const { container } = renderCreate();
    const units = (await screen.findByLabelText('Exact amount in smallest units')) as HTMLInputElement;
    fireEvent.change(units, { target: { value: '0' } });
    fireEvent.submit(container.querySelector('form') as HTMLFormElement);
    expect(
      await screen.findByText(/Check the amount\. Use a number like 10 or 10\.50/),
    ).toBeInTheDocument();
    expect(post).not.toHaveBeenCalled();
  });

  it('asks for a merchant first when there is no active project', async () => {
    get.mockImplementation((path: string) => {
      if (path === '/api/projects') return Promise.resolve({ projects: [] });
      return Promise.reject(new Error('unexpected ' + path));
    });
    const { container } = renderCreate();
    const project = (await screen.findByLabelText('Merchant project')) as HTMLSelectElement;
    expect(Array.from(project.options).map((o) => o.textContent)).toEqual([
      'No active merchant yet. Add one first.',
    ]);
    fireEvent.submit(container.querySelector('form') as HTMLFormElement);
    expect(await screen.findByText('Add a merchant first, then create an invoice.')).toBeInTheDocument();
    expect(post).not.toHaveBeenCalled();
  });

  it('sends the visible smallest-units value and shows the created invoice', async () => {
    post.mockResolvedValue({
      payment: {
        id: 'pay-9',
        projectId: 'p1',
        status: 'pending',
        expectedAmount: '10000000',
        receivedAmount: '0',
        depositAddress: '0x3333333333333333333333333333333333333333',
        netAmount: '8700000',
        operatorFee: '200000',
        platformFee: '1100000',
        tokenDecimals: 6,
        tokenSymbol: 'USDC',
        orderId: 'inv-2002',
        chainId: 84532,
      },
      checkoutUrl: '/#checkout/pay-9',
    });
    const { container } = renderCreate();
    await screen.findByLabelText('Merchant project');
    fireEvent.change(screen.getByLabelText('Order number'), { target: { value: 'inv-2002' } });
    fireEvent.change(screen.getByLabelText('Amount in US dollars'), { target: { value: '10.00' } });
    fireEvent.submit(container.querySelector('form') as HTMLFormElement);
    await waitFor(() => expect(post).toHaveBeenCalledTimes(1));
    expect(post).toHaveBeenCalledWith('/api/payments', {
      projectId: 'p1',
      chainId: 84532,
      orderId: 'inv-2002',
      baseAmount: '10000000',
    });
    expect(
      await screen.findByText('Invoice created. Deposit address: 0x3333333333333333333333333333333333333333'),
    ).toBeInTheDocument();
    expect(screen.getByText('Paid 10.00 USDC')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Open checkout and QR' })).toHaveAttribute(
      'href',
      '/checkout/pay-9',
    );
  });

  it('shows the server message when creation fails', async () => {
    post.mockRejectedValue(new ApiError('invoice amount too small', 400));
    const { container } = renderCreate();
    await screen.findByLabelText('Merchant project');
    fireEvent.change(screen.getByLabelText('Amount in US dollars'), { target: { value: '10.00' } });
    fireEvent.submit(container.querySelector('form') as HTMLFormElement);
    expect(await screen.findByText('invoice amount too small')).toBeInTheDocument();
  });
});
