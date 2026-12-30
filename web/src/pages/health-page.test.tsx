import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { render, screen } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { beforeEach, describe, expect, it, vi, type Mock } from 'vitest';
import { api } from '../lib/api/client';
import { HealthPage } from './health-page';

// The rendered behaviour is the retired pageHealth(): the database
// row in plain words with its badge, the custody line, and the
// networks set up, named.
vi.mock('../lib/api/client', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../lib/api/client')>();
  return { ...actual, api: { get: vi.fn(), post: vi.fn(), put: vi.fn() } };
});

const get = api.get as unknown as Mock;

function renderHealth() {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={queryClient}>
      <MemoryRouter initialEntries={['/node-health']}>
        <Routes>
          <Route path="/node-health" element={<HealthPage />} />
        </Routes>
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

beforeEach(() => {
  vi.clearAllMocks();
  get.mockImplementation((path: string) => {
    if (path === '/health') {
      return Promise.resolve({ status: 'ok', postgres: true, chains: [84532, 97] });
    }
    return Promise.reject(new Error('unexpected ' + path));
  });
});

describe('HealthPage', () => {
  it('renders the healthy database row, the custody line and the network names', async () => {
    renderHealth();
    expect(
      await screen.findByText('Database healthy. Records can be read and saved.'),
    ).toBeInTheDocument();
    expect(screen.getByText('Live')).toBeInTheDocument();
    expect(
      screen.getByText('No customer money or private keys are held on this node.'),
    ).toBeInTheDocument();
    expect(
      screen.getByText('Base Sepolia testnet, BNB Smart Chain testnet'),
    ).toBeInTheDocument();
  });

  it('renders the problem line and a Failed badge when the database is down', async () => {
    get.mockImplementation((path: string) => {
      if (path === '/health') return Promise.resolve({ status: 'unavailable', postgres: false, chains: [] });
      return Promise.reject(new Error('unexpected ' + path));
    });
    renderHealth();
    expect(
      await screen.findByText('Database problem. Check the database, then reload this page.'),
    ).toBeInTheDocument();
    expect(screen.getByText('Failed')).toBeInTheDocument();
    expect(screen.getByText('No network is set up yet.')).toBeInTheDocument();
  });
});
