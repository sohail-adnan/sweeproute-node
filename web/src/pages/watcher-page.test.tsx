import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { render, screen } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { beforeEach, describe, expect, it, vi, type Mock } from 'vitest';
import { ApiError, api } from '../lib/api/client';
import { WatcherPage } from './watcher-page';

// The rendered behaviour is the retired pageWatcher(): one row per
// network, the state line built word for word, Live only when the
// network is configured, error-free and identity-checked.
vi.mock('../lib/api/client', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../lib/api/client')>();
  return { ...actual, api: { get: vi.fn(), post: vi.fn() } };
});

const get = api.get as unknown as Mock;

const HEALTHY = {
  chainId: 84532,
  rpcConfigured: true,
  confirmationsRequired: 3,
  lastProcessedBlock: 12345,
  lastError: null,
  integrityVerified: true,
  integrityError: null,
};
const UNCONFIGURED = {
  chainId: 56,
  rpcConfigured: false,
  confirmationsRequired: 0,
  lastProcessedBlock: 0,
  lastError: null,
  integrityVerified: false,
  integrityError: null,
};
const BROKEN = {
  chainId: 97,
  rpcConfigured: true,
  confirmationsRequired: 5,
  lastProcessedBlock: 777,
  lastError: 'connection refused',
  integrityVerified: false,
  integrityError: 'wrong chain id',
};
const UNPROVEN = {
  chainId: 8453,
  rpcConfigured: true,
  confirmationsRequired: 2,
  lastProcessedBlock: 42,
  lastError: null,
  integrityVerified: false,
  integrityError: null,
};

function renderWatcher() {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={queryClient}>
      <MemoryRouter initialEntries={['/watcher']}>
        <Routes>
          <Route path="/watcher" element={<WatcherPage />} />
        </Routes>
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

beforeEach(() => {
  vi.clearAllMocks();
  get.mockImplementation((path: string) => {
    if (path === '/api/watcher/status') {
      return Promise.resolve({ chains: [HEALTHY, UNCONFIGURED, BROKEN, UNPROVEN] });
    }
    return Promise.reject(new Error('unexpected ' + path));
  });
});

describe('WatcherPage', () => {
  it('renders the healthy row with the checked line and a Live badge', async () => {
    renderWatcher();
    expect(
      await screen.findByText('Last block seen 12345. Needs 3 confirmation(s). Chain identity checked.'),
    ).toBeInTheDocument();
    expect(screen.getByText('Live')).toBeInTheDocument();
    expect(screen.getByText('Base Sepolia testnet')).toBeInTheDocument();
  });

  it('renders the unconfigured row with its own line and a Waiting badge', async () => {
    renderWatcher();
    expect(
      await screen.findByText('No network connection is set up for this chain yet.'),
    ).toBeInTheDocument();
    expect(screen.getAllByText('Waiting').length).toBeGreaterThan(0);
  });

  it('renders the problem and the unproven-identity lines word for word', async () => {
    renderWatcher();
    expect(
      await screen.findByText(
        'Last block seen 777. Needs 5 confirmation(s). Last problem: connection refused Chain identity not proven yet: wrong chain id',
      ),
    ).toBeInTheDocument();
    expect(
      screen.getByText('Last block seen 42. Needs 2 confirmation(s). Chain identity not proven yet.'),
    ).toBeInTheDocument();
  });

  it('shows the retired empty note when no networks are set up', async () => {
    get.mockImplementation((path: string) => {
      if (path === '/api/watcher/status') return Promise.resolve({ chains: [] });
      return Promise.reject(new Error('unexpected ' + path));
    });
    renderWatcher();
    expect(await screen.findByText('No networks are set up yet.')).toBeInTheDocument();
  });

  it('shows the switched-off line when the route answers 404', async () => {
    get.mockRejectedValue(new ApiError('route not found', 404));
    renderWatcher();
    expect(
      await screen.findByText('This part is switched off on this node, so there is nothing to show here.'),
    ).toBeInTheDocument();
  });
});
