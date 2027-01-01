import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { fireEvent, render, screen, within } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { beforeEach, describe, expect, it, vi, type Mock } from 'vitest';
import { api } from '../lib/api/client';
import { ConversionsPage } from './conversions-page';

// The rendered behaviour is the retired pageConversions() and
// offrampJobPanel(): one panel per job with the seven stage rows
// and their badges, the money rows the job has reached, and the
// stopped / final / estimate note for the job's state.
vi.mock('../lib/api/client', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../lib/api/client')>();
  return { ...actual, api: { get: vi.fn(), post: vi.fn(), put: vi.fn() } };
});

const get = api.get as unknown as Mock;
const post = api.post as unknown as Mock;

const PROJECTS = [
  {
    id: 'p1',
    name: 'Acme Store',
    recipientAddress: '0x4444444444444444444444444444444444444444',
    feePayerMode: 'merchant_absorbs',
    webhookUrl: 'https://merchant.example/webhook',
    operatorFeeBps: 200,
    disabledAt: null,
  },
  {
    id: 'p2',
    name: 'Old Store',
    recipientAddress: '0x5555555555555555555555555555555555555555',
    feePayerMode: 'customer_pays',
    webhookUrl: null,
    operatorFeeBps: 0,
    disabledAt: '2026-12-01T00:00:00Z',
  },
];

const BASE_JOB = {
  projectId: 'p1',
  walletEntryId: 'w1',
  walletAddress: '0x7777777777777777777777777777777777777777',
  chainId: 84532,
  asset: 'USDC',
  network: 'base',
  decimals: 6,
  amountMinor: 25500000,
  fiatCurrency: 'AED',
  failedStage: null,
  failureReason: null,
  depositAddress: '0x9999999999999999999999999999999999999999',
  depositMemo: null,
  estimateRate: null,
  estimateFiatMinor: null,
  estimateFeeMinor: null,
  transferTxHash: null,
  exchangeDepositId: null,
  creditedAmountMinor: null,
  sellOrderId: null,
  grossFiatMinor: null,
  tradingFeeFiatMinor: null,
  netFiatMinor: null,
  withdrawalId: null,
  withdrawalFeeFiatMinor: null,
  finalFiatMinor: null,
  createdAt: 1767000000,
  updatedAt: 1767000000,
};

const RUNNING_JOB = {
  ...BASE_JOB,
  id: 'j1',
  stage: 'credited',
  transferTxHash: '0xabc123',
  exchangeDepositId: 'dep-1',
  creditedAmountMinor: 25500000,
  estimateFiatMinor: 9300,
  estimateFeeMinor: 100,
};

const COMPLETED_JOB = {
  ...BASE_JOB,
  id: 'j2',
  stage: 'completed',
  transferTxHash: '0xdef456',
  exchangeDepositId: 'dep-2',
  creditedAmountMinor: 25500000,
  sellOrderId: 'ord-7',
  estimateFiatMinor: 9300,
  estimateFeeMinor: 100,
  grossFiatMinor: 9500,
  tradingFeeFiatMinor: 40,
  withdrawalId: 'wd-3',
  withdrawalFeeFiatMinor: 10,
  finalFiatMinor: 9450,
};

const FAILED_JOB = {
  ...BASE_JOB,
  id: 'j3',
  stage: 'sold',
  failedStage: 'sold',
  failureReason: 'the exchange rejected the sell',
  transferTxHash: '0xghi789',
  exchangeDepositId: 'dep-3',
  creditedAmountMinor: 25500000,
  sellOrderId: 'ord-8',
};

function renderConversions() {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={queryClient}>
      <MemoryRouter>
        <ConversionsPage />
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

function mockReads(jobs: unknown[]) {
  get.mockImplementation((path: string) => {
    if (path === '/api/rbac/me')
      return Promise.resolve({
        role: 'operator_admin',
        permissions: [
          { resource: 'fiat', action: 'read' },
          { resource: 'fiat', action: 'update' },
          { resource: 'project', action: 'read' },
        ],
      });
    if (path === '/api/projects') return Promise.resolve({ projects: PROJECTS });
    if (path === '/api/projects/p1/offramp/jobs') return Promise.resolve({ jobs });
    if (path === '/api/offramp/jobs') return Promise.resolve({ jobs: [COMPLETED_JOB] });
    if (path === '/api/projects/p1/offramp/jobs/j2') return Promise.resolve({ job: COMPLETED_JOB });
    return Promise.reject(new Error('unexpected ' + path));
  });
}

beforeEach(() => {
  vi.clearAllMocks();
  mockReads([RUNNING_JOB, COMPLETED_JOB, FAILED_JOB]);
  post.mockResolvedValue({ connection: { id: 'c1', status: 'active' } });
});

describe('ConversionsPage', () => {
  it('renders the active-only picker and one headed panel per job', async () => {
    renderConversions();
    const picker = (await screen.findByLabelText('Merchant')) as HTMLSelectElement;
    expect(Array.from(picker.options).map((o) => o.textContent)).toEqual(['Acme Store']);
    expect(await screen.findByText('25.50 USDC → AED · Credited at your exchange')).toBeInTheDocument();
    expect(screen.getByText('25.50 USDC → AED · Completed')).toBeInTheDocument();
    expect(screen.getByText('25.50 USDC → AED · Sold')).toBeInTheDocument();
  });

  it('shows the running job\u2019s stage badges, money rows and estimate note', async () => {
    renderConversions();
    expect(await screen.findByText('25.50 USDC → AED · Credited at your exchange')).toBeInTheDocument();
    // Stage badges across the three jobs: the running job marks
    // two stages complete; the completed job all seven; the
    // stopped job the four before its failed stage.
    expect(screen.getAllByText('Paid')).toHaveLength(2 + 7 + 4);
    expect(screen.getAllByText('Failed')).toHaveLength(1);
    expect(screen.getAllByText('Exchange deposit address')).toHaveLength(3);
    expect(screen.getAllByText('0x9999999999999999999999999999999999999999')).toHaveLength(3);
    expect(screen.getAllByText('Transfer transaction')).toHaveLength(3);
    expect(screen.getAllByText('Credited')).toHaveLength(3);
    expect(screen.getAllByText('25.50 USDC')).toHaveLength(3);
    expect(
      screen.getByText(
        "Estimated: about AED 93.00. This is an estimate from the exchange's current quote. The final amount is set by the market price when your sale executes, minus the exchange's fees.",
      ),
    ).toBeInTheDocument();
  });

  it('shows the completed job\u2019s final note with the movement and fee split', async () => {
    renderConversions();
    expect(await screen.findByText('25.50 USDC → AED · Completed')).toBeInTheDocument();
    expect(screen.getByText('Sale gross')).toBeInTheDocument();
    expect(screen.getByText('AED 95.00')).toBeInTheDocument();
    expect(screen.getByText('Exchange trading fee')).toBeInTheDocument();
    expect(screen.getByText('Bank payout')).toBeInTheDocument();
    expect(screen.getByText('Exchange withdrawal fee')).toBeInTheDocument();
    expect(
      screen.getByText(
        'Final: AED 94.50. Difference from the estimate: AED 1.50 — market movement AED 1.00, exchange fees AED 0.50 (trading fee AED 0.40, withdrawal fee AED 0.10). SweepRoute charged no fee on this conversion.',
      ),
    ).toBeInTheDocument();
  });

  it('shows the stopped job\u2019s notice with the money location and the stopped-here marker', async () => {
    renderConversions();
    expect(await screen.findByText('25.50 USDC → AED · Sold')).toBeInTheDocument();
    expect(screen.getByText('Stopped here.')).toBeInTheDocument();
    expect(
      screen.getByText(
        'Stopped at Sold: the exchange rejected the sell. Your money is in your exchange account. Nothing further will happen on this job. A new conversion starts a new job.',
      ),
    ).toBeInTheDocument();
  });

  it('links the page head to the wallet balance screen (packet S2)', async () => {
    renderConversions();
    expect(await screen.findByRole('link', { name: 'Wallet balance' })).toHaveAttribute(
      'href',
      '/wallet-balance',
    );
  });

  it('shows the empty note when there are no conversions yet', async () => {
    mockReads([]);
    renderConversions();
    expect(
      await screen.findByText('No conversions yet. Start one from Wallet balance.'),
    ).toBeInTheDocument();
  });

  it('keeps operator job oversight, project detail and second approval with Conversions', async () => {
    renderConversions();
    const section = (await screen.findByText('Off-ramp oversight (operator)')).closest('section') as HTMLElement;
    expect(await within(section).findByText(/USDC to AED · completed/)).toBeInTheDocument();
    fireEvent.change(within(section).getByLabelText('Connection identifier'), { target: { value: 'c1' } });
    fireEvent.click(within(section).getByRole('button', { name: 'Approve connection change' }));
    expect(await within(section).findByText(/Connection c1 is now active/)).toBeInTheDocument();
    expect(post).toHaveBeenCalledWith('/api/offramp/connections/c1/approve-change');
    fireEvent.change(within(section).getByLabelText('Job identifier'), { target: { value: 'j2' } });
    fireEvent.click(within(section).getByRole('button', { name: 'Read job' }));
    expect(await within(section).findByText(/Stage: completed/)).toBeInTheDocument();
    expect(get).toHaveBeenCalledWith('/api/projects/p1/offramp/jobs/j2');
  });
});
