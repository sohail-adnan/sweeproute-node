import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { afterEach, beforeEach, describe, expect, it, vi, type Mock } from 'vitest';
import { api } from '../lib/api/client';
import { EscrowPage } from './escrow-page';

// The rendered behaviour is the retired pageEscrow() + escrow.js
// refresh(): the warning banner, the row shape, the claim gate on
// the button, and the claim flow's status lines — driven here with
// a fake EIP-1193 provider, as the escrow claim probe drives the
// typed module. These tests restore the probe's row-rendering
// assertions as component tests (see lib/escrow.ts).
vi.mock('../lib/api/client', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../lib/api/client')>();
  return { ...actual, api: { get: vi.fn(), post: vi.fn() } };
});

const get = api.get as unknown as Mock;

const BENEFICIARY = '0x1111111111111111111111111111111111111111';
const FACTORY = '0x2222222222222222222222222222222222222222';

const FUNDED = {
  chainId: 84532,
  factory: FACTORY,
  beneficiary: BENEFICIARY,
  label: 'Project Acme Store',
  tokenSymbol: 'USDC',
  tokenDecimals: 6,
  pending: '5000000',
  rpcConfigured: true,
  readError: null,
};
const NO_RPC = {
  ...FUNDED,
  beneficiary: '0x3333333333333333333333333333333333333333',
  label: 'Project Beta Store',
  pending: null,
  rpcConfigured: false,
};
const EMPTY = {
  ...FUNDED,
  beneficiary: '0x4444444444444444444444444444444444444444',
  label: 'Project Gamma Store',
  pending: '0',
};

function renderEscrow() {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={queryClient}>
      <MemoryRouter initialEntries={['/escrow']}>
        <Routes>
          <Route path="/escrow" element={<EscrowPage />} />
          <Route path="/invoices" element={<p>Invoices screen</p>} />
        </Routes>
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

function setEthereum(provider: unknown) {
  (window as { ethereum?: unknown }).ethereum = provider;
}

beforeEach(() => {
  vi.clearAllMocks();
  get.mockImplementation((path: string) => {
    if (path === '/api/escrow') return Promise.resolve({ rows: [FUNDED, NO_RPC, EMPTY] });
    return Promise.reject(new Error('unexpected ' + path));
  });
});

afterEach(() => {
  setEthereum(undefined);
});

describe('EscrowPage', () => {
  it('renders the warning banner and the panel wording', async () => {
    renderEscrow();
    expect(await screen.findByText(/Escrow is tied to the OLD beneficiary wallet/)).toBeInTheDocument();
    expect(screen.getByText(/does NOT move escrow/)).toBeInTheDocument();
    expect(screen.getByText('Escrowed Funds')).toBeInTheDocument();
    expect(
      screen.getByText('Money held back because a payout wallet was blocked. It stays claimable by the old wallet.'),
    ).toBeInTheDocument();
  });

  it('returns to the Money section home', async () => {
    renderEscrow();
    fireEvent.click(await screen.findByRole('button', { name: 'Back to invoices' }));
    expect(await screen.findByText('Invoices screen')).toBeInTheDocument();
  });

  it('renders a row: chain and label, beneficiary, factory, formatted amount', async () => {
    renderEscrow();
    expect(await screen.findByText('Base Sepolia testnet · Project Acme Store')).toBeInTheDocument();
    expect(screen.getByText('Beneficiary (old wallet): ' + BENEFICIARY)).toBeInTheDocument();
    expect(screen.getAllByText('Factory: ' + FACTORY).length).toBeGreaterThan(0);
    expect(screen.getByText('Escrowed: 5.00 USDC (5000000 smallest units)')).toBeInTheDocument();
    const dest = screen.getAllByLabelText('Destination wallet (editable)')[0] as HTMLInputElement;
    expect(dest.value).toBe(BENEFICIARY);
  });

  it('shows the unavailable amount and gates the button when the read is missing', async () => {
    renderEscrow();
    expect(await screen.findByText('Escrowed: unavailable (no RPC configured)')).toBeInTheDocument();
    const buttons = screen.getAllByRole('button', { name: 'Claim escrowed funds' });
    expect(buttons[0]).toBeEnabled();
    expect(buttons[1]).toBeDisabled();
    expect(buttons[1]).toHaveAttribute('title', 'escrow balance unavailable (no RPC configured)');
    expect(buttons[2]).toBeDisabled();
    expect(buttons[2]).toHaveAttribute('title', 'no escrowed funds');
  });

  it('shows the retired empty note when there are no rows', async () => {
    get.mockImplementation((path: string) => {
      if (path === '/api/escrow') return Promise.resolve({ rows: [] });
      return Promise.reject(new Error('unexpected ' + path));
    });
    renderEscrow();
    expect(await screen.findByText('No beneficiary wallets yet. Create a project first.')).toBeInTheDocument();
  });

  it('shows the load failure in the list, as the retired page did', async () => {
    get.mockRejectedValue(new Error('database down'));
    renderEscrow();
    expect(await screen.findByText('Escrow unavailable: database down')).toBeInTheDocument();
  });

  it('says a wallet browser is needed when no wallet is present', async () => {
    renderEscrow();
    const button = (await screen.findAllByRole('button', { name: 'Claim escrowed funds' }))[0];
    fireEvent.click(button);
    expect(
      await screen.findByText('No browser wallet detected. Open this dashboard in a wallet browser to claim.'),
    ).toBeInTheDocument();
  });

  it('refuses a claim to the factory address through the gate', async () => {
    renderEscrow();
    await screen.findByText('Base Sepolia testnet · Project Acme Store');
    const dest = screen.getAllByLabelText('Destination wallet (editable)')[0];
    fireEvent.change(dest, { target: { value: FACTORY } });
    setEthereum({
      request: vi.fn().mockResolvedValue([BENEFICIARY]),
    });
    fireEvent.click(screen.getAllByRole('button', { name: 'Claim escrowed funds' })[0]);
    expect(await screen.findByText('destination cannot be the factory')).toBeInTheDocument();
  });

  it('runs the claim flow and confirms on a successful receipt', async () => {
    const request = vi.fn(async ({ method, params }: { method: string; params?: unknown }) => {
      switch (method) {
        case 'eth_requestAccounts':
          return [BENEFICIARY];
        case 'wallet_switchEthereumChain':
          return null;
        case 'eth_chainId':
          return '0x14a34';
        case 'eth_call': {
          const data = (params as Array<{ data: string }>)[0].data;
          if (data.startsWith('0x6d5ddf71')) return '0x' + '4c4b40'.padStart(64, '0');
          return '0x';
        }
        case 'eth_sendTransaction':
          return '0xtxhash123';
        case 'eth_getTransactionReceipt':
          return { status: '0x1' };
        default:
          throw new Error('unexpected method ' + method);
      }
    });
    setEthereum({ request });
    renderEscrow();
    const button = (await screen.findAllByRole('button', { name: 'Claim escrowed funds' }))[0];
    fireEvent.click(button);
    expect(await screen.findByText('Claim confirmed. Tx: 0xtxhash123')).toBeInTheDocument();
    const sent = request.mock.calls.find((c) => c[0].method === 'eth_sendTransaction');
    expect(sent).toBeDefined();
    const txParams = (sent?.[0].params as Array<{ to: string; data: string }>)[0];
    expect(txParams.to).toBe(FACTORY);
    expect(txParams.data).toBe(
      '0xf9b0631e' + '000000000000000000000000' + BENEFICIARY.slice(2).toLowerCase(),
    );
    // The confirmed claim refreshes the list, as the retired flow did.
    await waitFor(() =>
      expect(get.mock.calls.filter((c) => c[0] === '/api/escrow').length).toBeGreaterThan(1),
    );
  });

  it('reports a failed receipt without claiming success', async () => {
    const request = vi.fn(async ({ method, params }: { method: string; params?: unknown }) => {
      switch (method) {
        case 'eth_requestAccounts':
          return [BENEFICIARY];
        case 'wallet_switchEthereumChain':
          return null;
        case 'eth_chainId':
          return '0x14a34';
        case 'eth_call': {
          const data = (params as Array<{ data: string }>)[0].data;
          if (data.startsWith('0x6d5ddf71')) return '0x' + '4c4b40'.padStart(64, '0');
          return '0x';
        }
        case 'eth_sendTransaction':
          return '0xtxhash999';
        case 'eth_getTransactionReceipt':
          return { status: '0x0' };
        default:
          throw new Error('unexpected method ' + method);
      }
    });
    setEthereum({ request });
    renderEscrow();
    const button = (await screen.findAllByRole('button', { name: 'Claim escrowed funds' }))[0];
    fireEvent.click(button);
    expect(
      await screen.findByText(/Claim transaction failed on-chain\. Funds stay in escrow/),
    ).toBeInTheDocument();
  });
});
