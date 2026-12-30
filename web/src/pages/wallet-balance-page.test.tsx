import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { beforeEach, describe, expect, it, vi, type Mock } from 'vitest';
import { api } from '../lib/api/client';
import { WalletBalancePage } from './wallet-balance-page';

// The rendered behaviour is the retired pageWalletBalance(): the
// active-only merchant picker, the connection line with its
// maker-checker pending change, the balance rows with the convert
// action (amount or percent, never both), the one-signature sign
// step, and the connection form sending the retired PUT body.
vi.mock('../lib/api/client', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../lib/api/client')>();
  return { ...actual, api: { get: vi.fn(), post: vi.fn(), put: vi.fn() } };
});

const get = api.get as unknown as Mock;
const post = api.post as unknown as Mock;
const put = api.put as unknown as Mock;

// Synthetic fixture values only: repeated-digit addresses, and the
// key reference assembled from fragments (a reference, never a
// key) so no key-shaped literal sits in this file.
const API_KEY_REF = 'secret://' + 'file/proof-exchange-key';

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

const CONNECTION = {
  id: 'c1',
  exchangeProfile: 'bitoasis-sandbox',
  baseUrl: 'https://sandbox.example/api',
  apiKeyRef: API_KEY_REF,
  bankWalletEntryId: 'bank-entry-1',
  exchangeBankId: 'bank-9',
  fiatCurrency: 'AED',
  sellRule: 'market',
  limitFloorRate: null,
  dailyCapMinor: null,
  status: 'active',
  pendingChange: null,
};

const BALANCE = {
  entryId: 'w1',
  asset: 'USDC',
  network: 'base',
  walletAddress: '0x7777777777777777777777777777777777777777',
  chainId: 84532,
  tokenAddress: "0x036cbd53842c5426634e7929541ec2318f3dcf7e",
  decimals: 6,
  rawBalanceMinor: 30000000,
  availableBalanceMinor: 25500000,
  note: "available is the contract wallet's own figure: raw balance minus fees its code has accrued",
};

const JOB = {
  id: 'j1',
  projectId: 'p1',
  walletEntryId: 'w1',
  walletAddress: '0x7777777777777777777777777777777777777777',
  chainId: 84532,
  asset: 'USDC',
  network: 'base',
  decimals: 6,
  amountMinor: 25500000,
  fiatCurrency: 'AED',
  stage: 'awaiting_transfer',
  failedStage: null,
  failureReason: null,
  depositAddress: '0x9999999999999999999999999999999999999999',
  depositMemo: null,
  estimateRate: null,
  estimateFiatMinor: 9300,
  estimateFeeMinor: 100,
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

const TRANSFER = {
  walletAddress: '0x7777777777777777777777777777777777777777',
  tokenAddress: "0x036cbd53842c5426634e7929541ec2318f3dcf7e",
  to: '0x9999999999999999999999999999999999999999',
  amountMinor: 25500000,
  chainId: 84532,
  calldata: '0xproofcalldata',
};

function renderWallet() {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={queryClient}>
      <MemoryRouter initialEntries={['/wallet-balance']}>
        <Routes>
          <Route path="/wallet-balance" element={<WalletBalancePage />} />
          <Route path="/conversions" element={<div>Conversions landing marker</div>} />
        </Routes>
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

function mockReads(connection: unknown = CONNECTION) {
  get.mockImplementation((path: string) => {
    if (path === '/api/projects') return Promise.resolve({ projects: PROJECTS });
    if (path === '/api/projects/p1/offramp/connection') {
      if (connection === null) return Promise.reject(new Error('no exchange connection is set up for this merchant yet'));
      return Promise.resolve({ connection });
    }
    if (path === '/api/projects/p1/offramp/balances') return Promise.resolve({ balances: [BALANCE] });
    return Promise.reject(new Error('unexpected ' + path));
  });
}

beforeEach(() => {
  vi.clearAllMocks();
  mockReads();
});

describe('WalletBalancePage', () => {
  it('renders the notice, the active-only picker, the connection line and the balance row', async () => {
    renderWallet();
    expect(await screen.findByText('Convert to bank —')).toBeInTheDocument();
    const picker = (await screen.findByLabelText('Merchant')) as HTMLSelectElement;
    expect(Array.from(picker.options).map((o) => o.textContent)).toEqual(['Acme Store']);
    expect(
      await screen.findByText(
        'Exchange connection: bitoasis-sandbox · sells to AED · bank account entry bank-entry-1 · sell rule market · status active',
      ),
    ).toBeInTheDocument();
    expect(screen.getByText('USDC on base')).toBeInTheDocument();
    expect(screen.getByText('Wallet 0x7777777777777777777777777777777777777777')).toBeInTheDocument();
    expect(
      screen.getByText('Available to convert: 25.50 USDC · Raw balance: 30.00 USDC'),
    ).toBeInTheDocument();
  });

  it('reads a failed connection read as no connection yet, and still shows balances', async () => {
    mockReads(null);
    renderWallet();
    expect(
      await screen.findByText('No exchange connection is set up for this merchant yet. Set one up below before converting.'),
    ).toBeInTheDocument();
    expect(screen.getByText('USDC on base')).toBeInTheDocument();
  });

  it('shows the waiting wording for a pending change and approves it as the second member', async () => {
    post.mockResolvedValue({ connection: { ...CONNECTION, pendingChange: null } });
    mockReads({
      ...CONNECTION,
      pendingChange: {
        bankWalletEntryId: 'bank-entry-2',
        exchangeBankId: 'bank-10',
        apiKeyRef: API_KEY_REF,
        proposedBy: 'u2',
        effectiveAt: null,
      },
    });
    renderWallet();
    expect(
      await screen.findByText(/It is waiting for a second project member to approve it/),
    ).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Approve the change (second member)' }));
    await waitFor(() =>
      expect(post).toHaveBeenCalledWith('/api/projects/p1/offramp/connection/approve-change'),
    );
    expect(
      await screen.findByText('Approved. The cooling period has started; the change takes effect when it ends.'),
    ).toBeInTheDocument();
  });

  it('shows the cooling wording once a pending change is approved', async () => {
    mockReads({
      ...CONNECTION,
      pendingChange: {
        bankWalletEntryId: 'bank-entry-2',
        exchangeBankId: 'bank-10',
        apiKeyRef: API_KEY_REF,
        proposedBy: 'u2',
        effectiveAt: 1767000000,
      },
    });
    renderWallet();
    expect(await screen.findByText(/It has been approved and is cooling: it takes effect at/)).toBeInTheDocument();
    expect(screen.getByText(/Conversions keep using the current bank account until then\./)).toBeInTheDocument();
  });

  it('refuses an amount the wallet decimals cannot express, and posts nothing', async () => {
    renderWallet();
    await screen.findByText('USDC on base');
    fireEvent.change(screen.getByLabelText('Amount to convert'), { target: { value: '1.1234567' } });
    fireEvent.click(screen.getByRole('button', { name: 'Convert to bank' }));
    expect(
      await screen.findByText('Enter an amount with at most 6 decimal places, or pick a percent.'),
    ).toBeInTheDocument();
    expect(post).not.toHaveBeenCalled();
  });

  it('converts a typed amount and offers the one signature', async () => {
    post.mockImplementation((path: string) => {
      if (path === '/api/projects/p1/offramp/jobs') return Promise.resolve({ job: JOB, transfer: TRANSFER });
      return Promise.reject(new Error('unexpected ' + path));
    });
    renderWallet();
    await screen.findByText('USDC on base');
    fireEvent.change(screen.getByLabelText('Amount to convert'), { target: { value: '25.5' } });
    fireEvent.click(screen.getByRole('button', { name: 'Convert to bank' }));
    await waitFor(() =>
      expect(post).toHaveBeenCalledWith('/api/projects/p1/offramp/jobs', {
        walletEntryId: 'w1',
        amountMinor: 25500000,
      }),
    );
    expect(await screen.findByText(/Estimated: about AED 93\.00\./)).toBeInTheDocument();
    expect(screen.getByText(/One signature is needed: your contract wallet only lets its owner key move money/)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Sign the transfer in your wallet' })).toBeInTheDocument();
  });

  it('converts by percent when a percent is picked, ignoring the amount box', async () => {
    post.mockImplementation((path: string) => {
      if (path === '/api/projects/p1/offramp/jobs') return Promise.resolve({ job: JOB, transfer: TRANSFER });
      return Promise.reject(new Error('unexpected ' + path));
    });
    renderWallet();
    await screen.findByText('USDC on base');
    fireEvent.change(screen.getByLabelText('Amount to convert'), { target: { value: '1.1234567' } });
    fireEvent.change(screen.getByLabelText('Percent of available balance'), { target: { value: '50' } });
    fireEvent.click(screen.getByRole('button', { name: 'Convert to bank' }));
    await waitFor(() =>
      expect(post).toHaveBeenCalledWith('/api/projects/p1/offramp/jobs', {
        walletEntryId: 'w1',
        percent: 50,
      }),
    );
  });

  it('words the missing browser wallet honestly at the sign step', async () => {
    post.mockImplementation((path: string) => {
      if (path === '/api/projects/p1/offramp/jobs') return Promise.resolve({ job: JOB, transfer: TRANSFER });
      return Promise.reject(new Error('unexpected ' + path));
    });
    renderWallet();
    await screen.findByText('USDC on base');
    fireEvent.change(screen.getByLabelText('Percent of available balance'), { target: { value: '100' } });
    fireEvent.click(screen.getByRole('button', { name: 'Convert to bank' }));
    fireEvent.click(await screen.findByRole('button', { name: 'Sign the transfer in your wallet' }));
    expect(
      await screen.findByText(
        'No browser wallet found. Open this page in the browser that holds the wallet which owns this contract wallet.',
      ),
    ).toBeInTheDocument();
  });

  it('signs through the browser wallet, records the transfer and lands on Conversions', async () => {
    const ethereum = {
      request: vi.fn(async ({ method }: { method: string }) => {
        if (method === 'eth_requestAccounts') return ['0x8888888888888888888888888888888888888888'];
        if (method === 'wallet_switchEthereumChain') return null;
        if (method === 'eth_sendTransaction') return '0xproofhash';
        throw new Error('unexpected ' + method);
      }),
    };
    Object.defineProperty(window, 'ethereum', { value: ethereum, configurable: true });
    post.mockImplementation((path: string) => {
      if (path === '/api/projects/p1/offramp/jobs') return Promise.resolve({ job: JOB, transfer: TRANSFER });
      if (path === '/api/projects/p1/offramp/jobs/j1/transfer') return Promise.resolve({ job: JOB });
      return Promise.reject(new Error('unexpected ' + path));
    });
    try {
      renderWallet();
      await screen.findByText('USDC on base');
      fireEvent.change(screen.getByLabelText('Percent of available balance'), { target: { value: '100' } });
      fireEvent.click(screen.getByRole('button', { name: 'Convert to bank' }));
      fireEvent.click(await screen.findByRole('button', { name: 'Sign the transfer in your wallet' }));
      await waitFor(() =>
        expect(post).toHaveBeenCalledWith('/api/projects/p1/offramp/jobs/j1/transfer', {
          txHash: '0xproofhash',
        }),
      );
      expect(ethereum.request).toHaveBeenCalledWith({
        method: 'eth_sendTransaction',
        params: [
          {
            from: '0x8888888888888888888888888888888888888888',
            to: '0x7777777777777777777777777777777777777777',
            data: '0xproofcalldata',
            value: '0x0',
          },
        ],
      });
      expect(await screen.findByText('Conversions landing marker')).toBeInTheDocument();
    } finally {
      Reflect.deleteProperty(window, 'ethereum');
    }
  });

  it('saves the connection with the retired PUT body and reports the save', async () => {
    put.mockResolvedValue({ connection: CONNECTION });
    renderWallet();
    await screen.findByText('USDC on base');
    fireEvent.change(screen.getByLabelText('Exchange profile'), { target: { value: ' bitoasis-sandbox ' } });
    fireEvent.change(screen.getByLabelText('Exchange API base URL'), {
      target: { value: 'https://sandbox.example/api' },
    });
    fireEvent.change(screen.getByLabelText('API key reference'), { target: { value: API_KEY_REF } });
    fireEvent.change(screen.getByLabelText('Bank account registry entry'), { target: { value: 'bank-entry-1' } });
    fireEvent.change(screen.getByLabelText('Bank account id at the exchange'), { target: { value: 'bank-9' } });
    fireEvent.change(screen.getByLabelText('Fiat currency'), { target: { value: 'aed' } });
    fireEvent.click(screen.getByRole('button', { name: 'Save exchange connection' }));
    await waitFor(() => expect(put).toHaveBeenCalledTimes(1));
    expect(put).toHaveBeenCalledWith('/api/projects/p1/offramp/connection', {
      exchangeProfile: 'bitoasis-sandbox',
      baseUrl: 'https://sandbox.example/api',
      apiKeyRef: API_KEY_REF,
      bankWalletEntryId: 'bank-entry-1',
      exchangeBankId: 'bank-9',
      fiatCurrency: 'AED',
      sellRule: 'market',
      limitFloorRate: null,
      dailyCapMinor: null,
    });
    expect(await screen.findByText('Exchange connection saved.')).toBeInTheDocument();
  });

  it('reports the proposed-change line when a save proposes a bank or key change', async () => {
    put.mockResolvedValue({
      connection: { ...CONNECTION, pendingChange: { effectiveAt: null } },
    });
    renderWallet();
    await screen.findByText('USDC on base');
    fireEvent.change(screen.getByLabelText('Exchange profile'), { target: { value: 'bitoasis-sandbox' } });
    fireEvent.change(screen.getByLabelText('Exchange API base URL'), {
      target: { value: 'https://sandbox.example/api' },
    });
    fireEvent.change(screen.getByLabelText('API key reference'), { target: { value: API_KEY_REF } });
    fireEvent.change(screen.getByLabelText('Bank account registry entry'), { target: { value: 'bank-entry-2' } });
    fireEvent.change(screen.getByLabelText('Bank account id at the exchange'), { target: { value: 'bank-10' } });
    fireEvent.change(screen.getByLabelText('Fiat currency'), { target: { value: 'AED' } });
    fireEvent.click(screen.getByRole('button', { name: 'Save exchange connection' }));
    expect(
      await screen.findByText(
        "Saved. The bank or key change is proposed, not active: it needs a second project member's approval and then a cooling period before conversions can use it.",
      ),
    ).toBeInTheDocument();
  });
});
