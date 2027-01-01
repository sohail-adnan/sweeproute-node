import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi, type Mock } from 'vitest';
import { api } from '../lib/api/client';
import { ExchangeSection, FxSection, SandboxSection } from './fiat-rails-lab';

// Packet E2 sections of the Fiat rails console: the exchange
// status renders exactly as served (parked, no live environment,
// no client) and a conversion attempt surfaces the node's
// refusal; the FX providers render with their served
// attributions and a fetch renders the stored rates exactly as
// served; the sandbox renders as a test-only surface — a quote
// shows the node's served feeMinor (never a screen-computed
// fee), a collection is pending or simulated_failure only, and
// no line calls a sandbox record collected, confirmed or
// settled.
vi.mock('../lib/api/client', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../lib/api/client')>();
  return { ...actual, api: { get: vi.fn(), post: vi.fn(), put: vi.fn() } };
});

const get = api.get as unknown as Mock;
const post = api.post as unknown as Mock;

const PARKED = 'parked: no global exchange offers a sandbox/test API without account signup and KYC';

const PENDING = { id: 'sandbox-order-1', amountMinor: 50000, currency: 'INR', status: 'pending', sandbox: true };
const FAILED = { ...PENDING, status: 'simulated_failure' };

function mockGets() {
  get.mockImplementation((path: string) => {
    if (path === '/api/fiat/exchange/info')
      return Promise.resolve({
        environments: ['sandbox', 'test-fixtures'],
        liveEnvironment: false,
        liveSandbox: PARKED,
        clientConfigured: false,
      });
    if (path === '/api/fiat/fx/info')
      return Promise.resolve({
        providers: [
          { name: 'ecb', attribution: 'Reference rates published by the European Central Bank.', keyRequired: false },
          { name: 'frankfurter', attribution: 'Rates served by the Frankfurter API.', keyRequired: false },
        ],
      });
    if (path === '/api/fiat/sandbox/collections/sandbox-order-1') return Promise.resolve(PENDING);
    return Promise.reject(new Error('unmocked GET ' + path));
  });
}

function mockPosts() {
  post.mockImplementation((path: string) => {
    if (path === '/api/fiat/exchange/convert') return Promise.reject(new Error(PARKED));
    if (path === '/api/fiat/fx/fetch')
      return Promise.resolve({
        stored: [
          {
            rateRef: 'ecb:EUR:USD:2026-12-30',
            provider: 'ecb',
            base: 'EUR',
            quote: 'USD',
            rate: '1.0521',
            rateDate: '2026-12-30',
            fetchedAt: 1767000000,
          },
        ],
      });
    if (path === '/api/fiat/sandbox/quote')
      return Promise.resolve({ amountMinor: 50000, currency: 'INR', feeMinor: 1500, sandbox: true });
    if (path === '/api/fiat/sandbox/collections') return Promise.resolve(PENDING);
    if (path === '/api/fiat/sandbox/collections/sandbox-order-1/simulate-failure') return Promise.resolve(FAILED);
    return Promise.reject(new Error('unmocked POST ' + path));
  });
}

function renderSections() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={client}>
      <ExchangeSection />
      <FxSection />
      <SandboxSection />
    </QueryClientProvider>,
  );
}

function panel(title: string): HTMLElement {
  const section = screen.getByText(title).closest('section');
  if (!section) throw new Error('no panel for ' + title);
  return section as HTMLElement;
}

beforeEach(() => {
  vi.clearAllMocks();
  mockGets();
  mockPosts();
});

describe('Fiat exchange, FX and sandbox sections (packet E2)', () => {
  it('renders the exchange status exactly as served and surfaces the refusal of a conversion attempt', async () => {
    renderSections();
    const exchange = panel('Exchange conversion');
    await within(exchange).findByText(/Environments: sandbox, test-fixtures/);
    expect(within(exchange).getByText(/Live environment: no/)).toBeTruthy();
    expect(within(exchange).getByText(/Exchange client configured: no/)).toBeTruthy();
    expect(within(exchange).getByText(new RegExp('Live sandbox: ' + PARKED.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')))).toBeTruthy();
    fireEvent.click(within(exchange).getByRole('button', { name: 'Try conversion' }));
    expect(await within(exchange).findByText(new RegExp(PARKED.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')))).toBeTruthy();
    expect(post).toHaveBeenCalledWith('/api/fiat/exchange/convert', undefined);
  });

  it('renders the FX providers with their served attributions and the stored rates of a fetch', async () => {
    renderSections();
    const fx = panel('Foreign exchange rates');
    await within(fx).findByText(/ecb — Reference rates published by the European Central Bank\./);
    expect(within(fx).getByText(/frankfurter — Rates served by the Frankfurter API\./)).toBeTruthy();
    fireEvent.change(within(fx).getByLabelText('Base currency'), { target: { value: 'EUR' } });
    fireEvent.click(within(fx).getByRole('button', { name: 'Fetch and store rates' }));
    expect(await within(fx).findByText(/ecb:EUR:USD:2026-12-30 · ecb · EUR\/USD · 1\.0521 · 2026-12-30/)).toBeTruthy();
    expect(post).toHaveBeenCalledWith('/api/fiat/fx/fetch', { provider: 'ecb', base: 'EUR' });
  });

  it('quotes with the served fee only, records a pending sandbox collection and simulates its failure', async () => {
    renderSections();
    const sandbox = panel('Sandbox collections (test only)');
    expect(within(sandbox).getAllByText(/Sandbox · test only · no real money/).length).toBeGreaterThan(0);
    const amounts = within(sandbox).getAllByLabelText('Amount (minor units)');
    const currencies = within(sandbox).getAllByLabelText('Currency');
    fireEvent.change(amounts[0], { target: { value: '50000' } });
    fireEvent.change(currencies[0], { target: { value: 'INR' } });
    fireEvent.click(within(sandbox).getByRole('button', { name: 'Get quote' }));
    expect(
      await within(sandbox).findByText(/Sandbox quote: 50000 INR \(minor units\) · fee 1500 INR \(minor units\), as served/),
    ).toBeTruthy();
    expect(post).toHaveBeenCalledWith('/api/fiat/sandbox/quote', { amountMinor: 50000, currency: 'INR' });

    fireEvent.change(within(sandbox).getByLabelText('Collection identifier'), { target: { value: 'sandbox-order-1' } });
    fireEvent.change(amounts[1], { target: { value: '50000' } });
    fireEvent.change(currencies[1], { target: { value: 'INR' } });
    fireEvent.click(within(sandbox).getByRole('button', { name: 'Record sandbox collection' }));
    expect(await within(sandbox).findByText('State: pending')).toBeTruthy();
    expect(within(sandbox).getByText(/Nothing has been collected, confirmed or settled/)).toBeTruthy();
    expect(post).toHaveBeenCalledWith('/api/fiat/sandbox/collections', {
      id: 'sandbox-order-1',
      amountMinor: 50000,
      currency: 'INR',
    });

    fireEvent.click(within(sandbox).getByRole('button', { name: 'Record a simulated failure' }));
    expect(await within(sandbox).findByText('State: simulated_failure')).toBeTruthy();
    expect(within(sandbox).getByText(/no real payment failed and no money moved/)).toBeTruthy();
    expect(post).toHaveBeenCalledWith('/api/fiat/sandbox/collections/sandbox-order-1/simulate-failure', undefined);
  });

  it('looks a sandbox collection up by id and renders its served state', async () => {
    renderSections();
    const sandbox = panel('Sandbox collections (test only)');
    fireEvent.change(within(sandbox).getByLabelText('Collection identifier to look up'), {
      target: { value: 'sandbox-order-1' },
    });
    fireEvent.click(within(sandbox).getByRole('button', { name: 'Look up collection' }));
    await waitFor(() => expect(get).toHaveBeenCalledWith('/api/fiat/sandbox/collections/sandbox-order-1'));
    expect(await within(sandbox).findByText('State: pending')).toBeTruthy();
    expect(within(sandbox).getByText(/Sandbox collection sandbox-order-1 · 50000 INR/)).toBeTruthy();
  });
});
