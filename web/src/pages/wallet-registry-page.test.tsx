import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { beforeEach, describe, expect, it, vi, type Mock } from 'vitest';
import { api } from '../lib/api/client';
import { WalletRegistryPage } from './wallet-registry-page';

// Wallet registry (story N4): the screen binds the registry's
// twelve routes and renders what they serve, exactly as served —
// the operator and merchant entries with their status,
// verification and allowance figures in minor units, the fee pulls
// with their settlement state, and the registry audit. A pull with
// no settlement is accrued and owed, never settled; the fee_owed
// list and the fee-sweep attempts view stay honestly planned
// because no route serves them yet.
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
];

const OPERATOR_WALLET = {
  id: 'op-main-base',
  scope: { scope: 'operator' },
  kind: { kind: 'stablecoin', chain: 'base' },
  identifier: '0x1111111111111111111111111111111111111111',
  currency: 'USDC',
  status: 'active',
  verification: { evidence: 'attestation', by: 'operator', at: 1767000000 },
  limitMinor: null,
  allowanceCapMinor: 10000000,
  allowanceRemainingMinor: 8988000,
  allowanceReportingEnabled: false,
  policyEpoch: 0,
  verificationLabel: 'attested',
  statusName: 'active',
};

const MERCHANT_WALLET = {
  id: 'merchant-a-upi',
  scope: { scope: 'merchant', merchantId: 'p1' },
  kind: { kind: 'fiat', rail: 'upi' },
  identifier: 'merchant@okhdfcbank',
  currency: 'INR',
  status: 'verified',
  verification: { evidence: 'none' },
  limitMinor: 500000,
  allowanceCapMinor: null,
  allowanceRemainingMinor: null,
  allowanceReportingEnabled: false,
  policyEpoch: 2,
  verificationLabel: 'unverified',
  statusName: 'verified',
};

const FEE_PULLS = [
  {
    seq: 1,
    walletId: 'op-main-base',
    payerParty: 'operator-1',
    merchantId: 'p1',
    invoiceId: 'inv-1',
    amountMinor: 1012000,
    fx: { provider: 'proof-fx', rateDate: '2026-12-30', fetchedAt: 1767000000, rate: '83.250000' },
    source: 'fiatAllowancePull',
    settlement: { sweepTxRef: 'sweep-tx-1', settledAt: 1767100000 },
    at: 1767000100,
  },
  {
    seq: 2,
    walletId: 'op-main-base',
    payerParty: 'operator-1',
    merchantId: null,
    invoiceId: null,
    amountMinor: 250000,
    fx: null,
    source: 'cryptoSweepAccrual',
    settlement: null,
    at: 1767000200,
  },
];

const AUDIT = [
  {
    seq: 1,
    actor: 'operator@sweeproute.test',
    action: 'wallet.register',
    walletId: 'op-main-base',
    at: 1767000000,
    detail: 'registered stablecoin wallet on base',
  },
];

function renderRegistry() {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={queryClient}>
      <MemoryRouter initialEntries={['/wallet-registry']}>
        <Routes>
          <Route path="/wallet-registry" element={<WalletRegistryPage />} />
        </Routes>
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

function mockReads() {
  get.mockImplementation((path: string) => {
    if (path === '/api/projects') return Promise.resolve({ projects: PROJECTS });
    if (path === '/api/wallet-registry/wallets') return Promise.resolve({ wallets: [OPERATOR_WALLET] });
    if (path === '/api/wallet-registry/wallets/op-main-base') return Promise.resolve(OPERATOR_WALLET);
    if (path === '/api/projects/p1/wallet-registry/wallets') return Promise.resolve({ wallets: [MERCHANT_WALLET] });
    if (path === '/api/projects/p1/wallet-registry/wallets/merchant-a-upi') return Promise.resolve(MERCHANT_WALLET);
    if (path === '/api/wallet-registry/fee-pulls') return Promise.resolve({ feePulls: FEE_PULLS });
    if (path === '/api/wallet-registry/audit') return Promise.resolve({ audit: AUDIT });
    return Promise.reject(new Error('unexpected ' + path));
  });
  post.mockImplementation((path: string, body: unknown) => {
    if (path === '/api/wallet-registry/wallets') {
      const b = body as { id: string; kind: unknown; identifier: string; currency: string };
      return Promise.resolve({
        ...OPERATOR_WALLET,
        id: b.id,
        kind: b.kind,
        identifier: b.identifier,
        currency: b.currency,
        status: 'unverified',
        statusName: 'unverified',
        verification: { evidence: 'none' },
        verificationLabel: 'unverified',
        allowanceCapMinor: null,
        allowanceRemainingMinor: null,
      });
    }
    if (path.endsWith('/status')) return Promise.resolve(OPERATOR_WALLET);
    if (path.endsWith('/verify')) return Promise.resolve(OPERATOR_WALLET);
    if (path.endsWith('/allowance')) return Promise.resolve(OPERATOR_WALLET);
    return Promise.reject(new Error('unexpected post ' + path));
  });
}

beforeEach(() => {
  vi.clearAllMocks();
  mockReads();
});

describe('WalletRegistryPage', () => {
  it('renders the operator and merchant wallets exactly as served', async () => {
    renderRegistry();
    expect(await screen.findByText('op-main-base')).toBeInTheDocument();
    expect(screen.getByText('0x1111111111111111111111111111111111111111 · USDC · Stablecoin wallet on base')).toBeInTheDocument();
    expect(screen.getByText('Status active · Verification attested')).toBeInTheDocument();
    expect(screen.getByText('Fee-pull allowance: 8988000 remaining of 10000000 approved (minor units)')).toBeInTheDocument();
    expect(await screen.findByText('merchant-a-upi')).toBeInTheDocument();
    expect(screen.getByText('merchant@okhdfcbank · INR · Fiat account on upi')).toBeInTheDocument();
    expect(screen.getByText('Status verified · Verification unverified')).toBeInTheDocument();
    expect(screen.getByText('Per-payment limit: 500000 (minor units)')).toBeInTheDocument();
    expect(get).toHaveBeenCalledWith('/api/wallet-registry/wallets');
    expect(get).toHaveBeenCalledWith('/api/projects/p1/wallet-registry/wallets');
  });

  it('states the settled fee rule and never charges invoice money twice in its wording', async () => {
    renderRegistry();
    expect(await screen.findByText(/The platform fee is USD 1.00 plus 1% of the payment, locked when the invoice is created/)).toBeInTheDocument();
    expect(screen.getByText(/carries the same fee, pulled before the conversion runs/)).toBeInTheDocument();
    expect(screen.getByText(/is held in the fee_owed state — visible and audited/)).toBeInTheDocument();
    expect(screen.getByText(/never charged twice/)).toBeInTheDocument();
  });

  it('renders a settled pull as settled and an unsettled pull as owed, never settled', async () => {
    renderRegistry();
    expect(await screen.findByText('Pull 1 · op-main-base · payer operator-1 · Source fiatAllowancePull')).toBeInTheDocument();
    expect(screen.getByText('1012000 minor units')).toBeInTheDocument();
    expect(screen.getByText(/Settled by fee sweep sweep-tx-1/)).toBeInTheDocument();
    expect(screen.getByText('Pull 2 · op-main-base · payer operator-1 · Source cryptoSweepAccrual')).toBeInTheDocument();
    expect(screen.getByText('250000 minor units')).toBeInTheDocument();
    const unsettled = screen.getAllByText('Not yet collected — accrued and owed, not settled');
    expect(unsettled).toHaveLength(1);
    expect(screen.getByText(/Stored rate 83.250000 from proof-fx/)).toBeInTheDocument();
  });

  it('keeps the fee_owed list and the fee-sweep attempts view honestly planned, with their reasons', async () => {
    renderRegistry();
    expect(await screen.findByText(/serves no list of the payments in that state yet/)).toBeInTheDocument();
    expect(screen.getByText(/the money stays held and owed, never settled or confirmed/)).toBeInTheDocument();
    expect(screen.getByText(/no route serves those records yet \(foundation defect G-6\)/)).toBeInTheDocument();
  });

  it('renders the registry audit with actor, action and detail', async () => {
    renderRegistry();
    expect(await screen.findByText('wallet.register · wallet op-main-base · by operator@sweeproute.test')).toBeInTheDocument();
    expect(screen.getByText('registered stablecoin wallet on base')).toBeInTheDocument();
  });

  it('opens the one-wallet detail through the single-wallet route', async () => {
    renderRegistry();
    const viewButtons = await screen.findAllByRole('button', { name: 'View wallet' });
    fireEvent.click(viewButtons[0]);
    expect(await screen.findByText('Scope: operator')).toBeInTheDocument();
    expect(get).toHaveBeenCalledWith('/api/wallet-registry/wallets/op-main-base');
    expect(screen.getByText('Fee auto-sweep: no signed threshold or hard cap is set on this wallet.')).toBeInTheDocument();
    expect(screen.getByText('Signed policy epoch applied: 0')).toBeInTheDocument();
  });

  it('registers an operator wallet with the served body shape and reports the save', async () => {
    renderRegistry();
    expect(await screen.findByText('op-main-base')).toBeInTheDocument();
    const form = screen.getAllByPlaceholderText('e.g. op-main-base')[0];
    fireEvent.change(form, { target: { value: 'op-rail-upi' } });
    fireEvent.change(screen.getAllByPlaceholderText('Public address or rail identifier')[0], {
      target: { value: 'operator@okhdfcbank' },
    });
    fireEvent.change(screen.getAllByPlaceholderText('e.g. USDC or INR')[0], { target: { value: 'INR' } });
    fireEvent.click(screen.getByRole('button', { name: 'Register for this operator' }));
    expect(await screen.findByText('Wallet registered.')).toBeInTheDocument();
    expect(post).toHaveBeenCalledWith('/api/wallet-registry/wallets', {
      id: 'op-rail-upi',
      kind: { kind: 'stablecoin', chain: 'base' },
      identifier: 'operator@okhdfcbank',
      currency: 'INR',
    });
  });

  it('applies a status change through the status route', async () => {
    renderRegistry();
    expect(await screen.findByText('op-main-base')).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText('New status for op-main-base'), { target: { value: 'paused' } });
    const applyButtons = screen.getAllByRole('button', { name: 'Apply status' });
    fireEvent.click(applyButtons[0]);
    await waitFor(() =>
      expect(post).toHaveBeenCalledWith('/api/wallet-registry/wallets/op-main-base/status', { status: 'paused' }),
    );
    expect(await screen.findByText('Wallet status saved.')).toBeInTheDocument();
  });

  it('records an attestation through the verify route and never calls it bank-verified', async () => {
    renderRegistry();
    expect(await screen.findByText('op-main-base')).toBeInTheDocument();
    fireEvent.change(screen.getByPlaceholderText('Your name or role'), { target: { value: 'operator' } });
    fireEvent.click(screen.getByRole('button', { name: 'Record attestation' }));
    await waitFor(() => expect(post).toHaveBeenCalled());
    const verifyCall = post.mock.calls.find((c: unknown[]) => String(c[0]).endsWith('/verify'));
    expect(verifyCall?.[0]).toBe('/api/wallet-registry/wallets/op-main-base/verify');
    expect(verifyCall?.[1]).toMatchObject({ verification: { evidence: 'attestation', by: 'operator' } });
    expect(await screen.findByText('Attestation recorded. An attestation is never shown as bank-verified.')).toBeInTheDocument();
  });

  it('approves an allowance cap through the allowance route', async () => {
    renderRegistry();
    expect(await screen.findByText('op-main-base')).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText('New allowance cap (minor units)'), { target: { value: '5000000' } });
    fireEvent.click(screen.getByRole('button', { name: 'Approve allowance' }));
    await waitFor(() =>
      expect(post).toHaveBeenCalledWith('/api/wallet-registry/wallets/op-main-base/allowance', { capMinor: 5000000 }),
    );
    expect(await screen.findByText('Allowance approved.')).toBeInTheDocument();
  });

  it('refuses a non-integer allowance cap on the screen and posts nothing', async () => {
    renderRegistry();
    expect(await screen.findByText('op-main-base')).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText('New allowance cap (minor units)'), { target: { value: '12.5' } });
    fireEvent.click(screen.getByRole('button', { name: 'Approve allowance' }));
    expect(await screen.findByText('Enter the allowance cap as a whole number of minor units.')).toBeInTheDocument();
    expect(post.mock.calls.some((c: unknown[]) => String(c[0]).endsWith('/allowance'))).toBe(false);
  });

  it('shows the refusal with the server’s own message when the wallets read is refused', async () => {
    get.mockImplementation((path: string) => {
      if (path === '/api/wallet-registry/wallets') return Promise.reject(new Error('insufficient role'));
      if (path === '/api/projects') return Promise.resolve({ projects: PROJECTS });
      if (path === '/api/projects/p1/wallet-registry/wallets') return Promise.resolve({ wallets: [] });
      if (path === '/api/wallet-registry/fee-pulls') return Promise.resolve({ feePulls: [] });
      if (path === '/api/wallet-registry/audit') return Promise.resolve({ audit: [] });
      return Promise.reject(new Error('unexpected ' + path));
    });
    renderRegistry();
    expect(await screen.findByText('This list could not be loaded. The node said: insufficient role')).toBeInTheDocument();
  });
});
