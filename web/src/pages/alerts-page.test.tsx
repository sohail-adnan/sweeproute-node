import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { render, screen } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { beforeEach, describe, expect, it, vi, type Mock } from 'vitest';
import { ApiError, api } from '../lib/api/client';
import { AlertsPage } from './alerts-page';

// The rendered behaviour is the retired pageAlerts(): one row per
// problem, the kind with underscores as spaces, a Failed badge for
// high severity and Waiting for the rest; the calm note when empty.
vi.mock('../lib/api/client', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../lib/api/client')>();
  return { ...actual, api: { get: vi.fn(), post: vi.fn(), put: vi.fn() } };
});

const get = api.get as unknown as Mock;

function renderAlerts() {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={queryClient}>
      <MemoryRouter initialEntries={['/alerts']}>
        <Routes>
          <Route path="/alerts" element={<AlertsPage />} />
        </Routes>
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

beforeEach(() => {
  vi.clearAllMocks();
  get.mockImplementation((path: string) => {
    if (path === '/api/alerts') {
      return Promise.resolve({
        alerts: [
          { kind: 'backup_stale', severity: 'high', message: 'The newest backup is too old.' },
          { kind: 'relayer_gas_low', severity: 'low', message: 'Top up the relayer soon.' },
        ],
      });
    }
    return Promise.reject(new Error('unexpected ' + path));
  });
});

describe('AlertsPage', () => {
  it('renders each alert with its kind spaced out and its severity badge', async () => {
    renderAlerts();
    expect(await screen.findByText('backup stale')).toBeInTheDocument();
    expect(screen.getByText('The newest backup is too old.')).toBeInTheDocument();
    expect(screen.getByText('Failed')).toBeInTheDocument();
    expect(screen.getByText('relayer gas low')).toBeInTheDocument();
    expect(screen.getByText('Waiting')).toBeInTheDocument();
  });

  it('shows the calm note when there are no alerts', async () => {
    get.mockImplementation((path: string) => {
      if (path === '/api/alerts') return Promise.resolve({ alerts: [] });
      return Promise.reject(new Error('unexpected ' + path));
    });
    renderAlerts();
    expect(await screen.findByText('No alerts. Everything looks calm.')).toBeInTheDocument();
  });

  it('shows the switched-off line when the route answers 404', async () => {
    get.mockRejectedValue(new ApiError('route not found', 404));
    renderAlerts();
    expect(
      await screen.findByText('This part is switched off on this node, so there is nothing to show here.'),
    ).toBeInTheDocument();
  });
});
