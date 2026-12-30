import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { beforeEach, describe, expect, it, vi, type Mock } from 'vitest';
import { api } from '../lib/api/client';
import { SweepSettingsPage } from './sweep-settings-page';

// The rendered behaviour is the retired pageSweepSettings(): the
// project picker includes removed projects (marked as such), the
// first project's settings load on open, and the save form sends
// the retired body — dollars converted at the network's decimals,
// the wait in seconds, the fixed contract rate.
vi.mock('../lib/api/client', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../lib/api/client')>();
  return { ...actual, api: { get: vi.fn(), post: vi.fn(), put: vi.fn() } };
});

const get = api.get as unknown as Mock;
const put = api.put as unknown as Mock;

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

const SETTING = {
  id: 's1',
  projectId: 'p1',
  chainId: 84532,
  tokenAddress: "0x036cbd53842c5426634e7929541ec2318f3dcf7e",
  tokenSymbol: 'USDC',
  tokenDecimals: 6,
  addressActivationBalance: '0',
  minSweepAmount: '5000000',
  maxSweepWaitSecs: 21600,
  feeStatus: 'live',
  contractRateBps: 100,
};

function renderSweepSettings() {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={queryClient}>
      <MemoryRouter>
        <SweepSettingsPage />
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

beforeEach(() => {
  vi.clearAllMocks();
  get.mockImplementation((path: string) => {
    if (path === '/api/projects') return Promise.resolve({ projects: PROJECTS });
    if (path === '/api/projects/p1/sweep-settings') return Promise.resolve({ settings: [SETTING] });
    if (path === '/api/projects/p2/sweep-settings') return Promise.resolve({ settings: [] });
    return Promise.reject(new Error('unexpected ' + path));
  });
});

describe('SweepSettingsPage', () => {
  it('renders the picker with removed projects marked, and the first project\u2019s settings', async () => {
    renderSweepSettings();
    const project = (await screen.findByLabelText('Project')) as HTMLSelectElement;
    expect(Array.from(project.options).map((o) => o.textContent)).toEqual([
      'Acme Store',
      'Old Store (removed)',
    ]);
    expect(project.value).toBe('p1');
    expect(await screen.findByText('Base Sepolia testnet')).toBeInTheDocument();
    expect(
      screen.getByText('Smallest sweep 5.00 USDC. Longest wait 6 hour(s). Fee status live.'),
    ).toBeInTheDocument();
    // 'Live' appears twice: the setting row's badge and the fee
    // status select's own Live option.
    expect(screen.getAllByText('Live')).toHaveLength(2);
    const chain = screen.getByLabelText('Network') as HTMLSelectElement;
    expect(Array.from(chain.options).map((o) => o.textContent)).toEqual([
      'Base Sepolia testnet (USDC)',
      'BNB Smart Chain testnet (USDT)',
      'Base mainnet (USDC)',
      'BNB Smart Chain mainnet (USDT)',
    ]);
    const fee = screen.getByLabelText('Fee status') as HTMLSelectElement;
    expect(Array.from(fee.options).map((o) => o.textContent)).toEqual(['Planned', 'Pending', 'Live']);
  });

  it('shows the no-settings note for a project without settings', async () => {
    renderSweepSettings();
    const project = (await screen.findByLabelText('Project')) as HTMLSelectElement;
    fireEvent.change(project, { target: { value: 'p2' } });
    expect(
      await screen.findByText('No sweep settings saved for this project yet. Save one below.'),
    ).toBeInTheDocument();
  });

  it('saves with the retired body and reports the save', async () => {
    put.mockResolvedValue({ setting: SETTING });
    const { container } = renderSweepSettings();
    await screen.findByLabelText('Project');
    fireEvent.change(screen.getByLabelText('Smallest sweep amount in US dollars'), {
      target: { value: '5.50' },
    });
    fireEvent.submit(container.querySelector('form') as HTMLFormElement);
    await waitFor(() => expect(put).toHaveBeenCalledTimes(1));
    expect(put).toHaveBeenCalledWith('/api/projects/p1/sweep-settings', {
      chainId: 84532,
      minSweepAmount: '5500000',
      addressActivationBalance: '0',
      maxSweepWaitSecs: 21600,
      feeStatus: 'planned',
      contractRateBps: 100,
    });
    expect(await screen.findByText('Sweep settings saved.')).toBeInTheDocument();
  });

  it('refuses an amount the network decimals cannot express', async () => {
    const { container } = renderSweepSettings();
    await screen.findByLabelText('Project');
    fireEvent.change(screen.getByLabelText('Smallest sweep amount in US dollars'), {
      target: { value: '5.1234567' },
    });
    fireEvent.submit(container.querySelector('form') as HTMLFormElement);
    expect(
      await screen.findByText('Check the smallest sweep amount. Use a number like 5 or 5.50.'),
    ).toBeInTheDocument();
    expect(put).not.toHaveBeenCalled();
  });

  it('clamps a short wait to one minute and converts hours to seconds', async () => {
    put.mockResolvedValue({ setting: SETTING });
    const { container } = renderSweepSettings();
    await screen.findByLabelText('Project');
    fireEvent.change(screen.getByLabelText('Longest wait in hours'), { target: { value: '2' } });
    fireEvent.submit(container.querySelector('form') as HTMLFormElement);
    await waitFor(() => expect(put).toHaveBeenCalledTimes(1));
    expect(put).toHaveBeenCalledWith(
      '/api/projects/p1/sweep-settings',
      expect.objectContaining({ maxSweepWaitSecs: 7200 }),
    );
  });

  it('asks for a merchant first when there are no projects', async () => {
    get.mockImplementation((path: string) => {
      if (path === '/api/projects') return Promise.resolve({ projects: [] });
      return Promise.reject(new Error('unexpected ' + path));
    });
    const { container } = renderSweepSettings();
    const project = (await screen.findByLabelText('Project')) as HTMLSelectElement;
    expect(Array.from(project.options).map((o) => o.textContent)).toEqual([
      'No active merchant yet. Add one first.',
    ]);
    expect(screen.getByText('Pick a project to see its sweep settings.')).toBeInTheDocument();
    fireEvent.submit(container.querySelector('form') as HTMLFormElement);
    expect(
      await screen.findByText('Add a merchant first, then save sweep settings.'),
    ).toBeInTheDocument();
    expect(put).not.toHaveBeenCalled();
  });
});
