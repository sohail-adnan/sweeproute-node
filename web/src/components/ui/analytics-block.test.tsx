import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi, type Mock } from 'vitest';
import { api } from '../../lib/api/client';
import { AnalyticsBlock } from './analytics-block';

// N-UI1 analytics block: the totals served by
// GET /api/analytics/totals render per token group, and the range
// control is a view control — switching it re-reads with the new
// range and stores nothing.
vi.mock('../../lib/api/client', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../../lib/api/client')>();
  return { ...actual, api: { get: vi.fn(), post: vi.fn(), put: vi.fn() } };
});

const get = api.get as unknown as Mock;

function totals(volume: string) {
  return {
    rangeDays: 30,
    groups: [
      {
        projectId: null,
        tokenSymbol: 'USDC',
        tokenDecimals: 6,
        volume,
        count: 3,
        paidCount: 2,
        expiredCount: 1,
        operatorCommission: '40000',
        platformCommission: '42000',
      },
    ],
  };
}

function renderBlock() {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={queryClient}>
      <AnalyticsBlock />
    </QueryClientProvider>,
  );
}

beforeEach(() => {
  vi.clearAllMocks();
  get.mockImplementation((path: string) => {
    if (path.startsWith('/api/analytics/totals?range=7d')) return Promise.resolve(totals('1000000'));
    if (path.startsWith('/api/analytics/totals')) return Promise.resolve(totals('9000000'));
    return Promise.reject(new Error('unexpected ' + path));
  });
});

describe('AnalyticsBlock', () => {
  it('renders the served totals for the default 30 day range', async () => {
    renderBlock();
    await waitFor(() => expect(screen.getByLabelText('9.00 USDC')).toBeInTheDocument());
    expect(screen.getByText('Payments')).toBeInTheDocument();
    expect(screen.getByText('Paid')).toBeInTheDocument();
    expect(screen.getByText('Expired')).toBeInTheDocument();
    expect(get).toHaveBeenCalledWith(expect.stringContaining('range=30d'));
  });

  it('switching the range pill re-reads with the new range only', async () => {
    renderBlock();
    await waitFor(() => expect(screen.getByLabelText('9.00 USDC')).toBeInTheDocument());
    fireEvent.click(screen.getByRole('tab', { name: '7 days' }));
    await waitFor(() => expect(screen.getByLabelText('1.00 USDC')).toBeInTheDocument());
    expect(get).toHaveBeenCalledWith(expect.stringContaining('range=7d'));
    const tab = screen.getByRole('tab', { name: '7 days' });
    expect(tab).toHaveAttribute('aria-selected', 'true');
  });
});
