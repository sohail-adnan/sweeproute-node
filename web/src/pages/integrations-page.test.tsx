import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { fireEvent, render, screen, within } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { beforeEach, describe, expect, it, vi, type Mock } from 'vitest';
import { api } from '../lib/api/client';
import { IntegrationsPage } from './integrations-page';

// Integrations console (story N6): the screen binds the Whop,
// Shopify, card on-ramp, on-ramp embed, smart-bridge and remote
// patch routes and renders what they serve, exactly as served.
// The pinned behaviours: while the reads are in flight the
// sections show the shared loading state; the fee rule panel
// states the platform fee as a rule (USD 1.00 plus 1%) with no
// fee worked out anywhere on the screen; the Whop connection
// view renders the served connection, disclosure and published
// fees; and the payout-target panel renders the served target
// (address, asset, network, steps and warnings) or, when the
// node serves no target, the honest none-yet line — the panel is
// a display, never a money path.
vi.mock('../lib/api/client', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../lib/api/client')>();
  return { ...actual, api: { get: vi.fn(), post: vi.fn(), put: vi.fn() } };
});

const get = api.get as unknown as Mock;
const post = api.post as unknown as Mock;

const PROJECTS = {
  projects: [
    {
      id: 'p1',
      name: 'Acme Store',
      recipientAddress: '0x4444444444444444444444444444444444444444',
      feePayerMode: 'merchant_absorbs',
      webhookUrl: 'https://merchant.example/webhook',
      operatorFeeBps: 200,
      disabledAt: null,
    },
  ],
};

const CONNECTION = {
  id: 'conn-1',
  projectId: 'p1',
  accountId: 'biz_123',
  apiKeyRef: 'secret://whop/api-key',
  webhookSecretRef: 'secret://whop/webhook',
  category: 'software',
  categoryNote: null,
  status: 'connected',
  termsVersion: 3,
  termsAcknowledgedAt: '2026-12-30T00:00:00Z',
  createdAt: '2026-12-30T00:00:00Z',
};

const CONNECTION_VIEW = {
  connection: CONNECTION,
  disclosure: 'Whop settles card payments to the merchant account.',
  disclosureVersion: 3,
  publishedFees: {
    cardDomestic: '2.9% + 30c',
    cardInternationalExtra: '1.5%',
    currencyConversionExtra: '1%',
    disputeFee: '15 USD',
    settlement: 'T+2',
    note: 'Fees are set by Whop.',
  },
  payoutTarget: {
    address: '0x5555555555555555555555555555555555555555',
    asset: 'USDC',
    network: 'base',
    steps: ['Open Whop payout settings', 'Add this wallet as the crypto payout method'],
    warnings: ['Double-check the network before saving.'],
  },
};

const CONNECTION_VIEW_NO_TARGET = { ...CONNECTION_VIEW, payoutTarget: null };

function mockGets(view: unknown = CONNECTION_VIEW) {
  get.mockImplementation((path: string) => {
    if (path === '/api/projects') return Promise.resolve(PROJECTS);
    if (path === '/api/whop/connections') return Promise.resolve({ connections: [CONNECTION] });
    if (path === '/api/projects/p1/whop/connection') return Promise.resolve(view);
    if (path === '/api/projects/p1/whop/sessions') return Promise.resolve({ sessions: [] });
    if (path === '/api/projects/p1/whop/ledger') return Promise.resolve({ events: [] });
    if (path === '/api/projects/p1/whop/payout-receipts') return Promise.resolve({ receipts: [] });
    if (path === '/api/shopify/status') return Promise.resolve({ configured: false, shops: [] });
    if (path === '/api/smart-bridge/policy') return Promise.resolve({ maxSpreadBps: 50, maxQuoteWindowSecs: 60 });
    if (path === '/api/remote-patches')
      return Promise.resolve({ patches: [], currentVersion: null, currentChecksum: null, killSwitchEngaged: false });
    return Promise.reject(new Error('unmocked GET ' + path));
  });
}

function renderPage() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={client}>
      <MemoryRouter>
        <IntegrationsPage />
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

function panel(title: string): HTMLElement {
  const section = screen.getByText(title).closest('section');
  if (!section) throw new Error('no panel for ' + title);
  return section as HTMLElement;
}

async function pickProject() {
  const whop = panel('Whop');
  const picker = await within(whop).findByLabelText('Merchant project');
  fireEvent.change(picker, { target: { value: 'p1' } });
  return whop;
}

beforeEach(() => {
  vi.clearAllMocks();
  mockGets();
  post.mockResolvedValue({});
});

describe('Integrations console (story N6)', () => {
  it('shows the shared loading state while the section reads are in flight', () => {
    get.mockImplementation(() => new Promise(() => {}));
    renderPage();
    expect(screen.getAllByRole('status', { name: 'Loading' }).length).toBeGreaterThan(0);
    expect(screen.queryByText(/Wallet address:/)).toBeNull();
  });

  it('states the fee rule as served text and renders every integration section', async () => {
    renderPage();
    expect(
      await screen.findByText(/The platform fee is USD 1\.00 plus 1% of the payment, and it is always collected/),
    ).toBeTruthy();
    for (const title of ['Whop', 'Shopify', 'Card on-ramp', 'On-ramp embed sessions', 'Smart bridge', 'Remote patch']) {
      expect(panel(title)).toBeTruthy();
    }
    // The bridge policy renders exactly as the node served it.
    const bridge = panel('Smart bridge');
    expect(await within(bridge).findByText(/Spread cap: 50 basis points · Longest quote window: 60 seconds/)).toBeTruthy();
  });

  it('renders the served Whop connection and its payout target panel', async () => {
    renderPage();
    const whop = await pickProject();
    expect(await within(whop).findByText('Status: connected')).toBeTruthy();
    expect(within(whop).getByText('Whop account: biz_123')).toBeTruthy();
    expect(within(whop).getByText('Whop terms disclosure (version 3)')).toBeTruthy();
    expect(within(whop).getByText('Payout target')).toBeTruthy();
    expect(within(whop).getByText('Wallet address: 0x5555555555555555555555555555555555555555')).toBeTruthy();
    expect(within(whop).getByText('Asset: USDC')).toBeTruthy();
    expect(within(whop).getByText('Network: base')).toBeTruthy();
    expect(within(whop).getByText('Add this wallet as the crypto payout method')).toBeTruthy();
    expect(within(whop).getByText('Double-check the network before saving.')).toBeTruthy();
    // The operator oversight list renders the same connection read-only.
    expect(within(whop).getByText('biz_123 · connected')).toBeTruthy();
  });

  it('renders the honest none-yet line when the node serves no payout target', async () => {
    mockGets(CONNECTION_VIEW_NO_TARGET);
    renderPage();
    const whop = await pickProject();
    expect(
      await within(whop).findByText('This project has no provisioned wallet yet, so there is no payout target to show.'),
    ).toBeTruthy();
    expect(within(whop).queryByText(/Wallet address:/)).toBeNull();
  });
});
