import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { fireEvent, render, screen } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi, type Mock } from 'vitest';
import { ApiError, api } from '../lib/api/client';
import { CloudAuditPage } from './cloud-audit-page';

vi.mock('../lib/api/client', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../lib/api/client')>();
  return { ...actual, api: { get: vi.fn(), post: vi.fn(), put: vi.fn(), delete: vi.fn() } };
});

const get = api.get as unknown as Mock;

const PAGE_ONE = {
  auditLogs: [
    {
      id: 42,
      chainId: 84532,
      operatorCollector: '0x1111111111111111111111111111111111111111',
      recipient: '0x2222222222222222222222222222222222222222',
      oldFlatUsdMicros: 500000,
      newFlatUsdMicros: 1000000,
      oldPlatformBps: 100,
      newPlatformBps: 120,
      oldOperatorBps: null,
      newOperatorBps: 200,
      actor: 'admin-1',
      reason: 'Weekly review',
      createdAt: '2026-12-30T10:00:00Z',
    },
  ],
  nextCursor: '42',
};
const PAGE_TWO = {
  auditLogs: [{ ...PAGE_ONE.auditLogs[0], id: 41, actor: 'admin-2', reason: null, oldFlatUsdMicros: null }],
  nextCursor: null,
};

function renderPage() {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={queryClient}>
      <CloudAuditPage />
    </QueryClientProvider>,
  );
}

beforeEach(() => {
  vi.clearAllMocks();
  get.mockImplementation((path: string) => {
    if (path === '/admin/audit-log?limit=100') return Promise.resolve(PAGE_ONE);
    if (path === '/admin/audit-log?limit=100&cursor=42') return Promise.resolve(PAGE_TWO);
    if (path === '/admin/search?q=weekly') {
      return Promise.resolve({
        results: [{ seq: 7, actor: 'admin-1', action: 'policy.update', detail: 'weekly fee change' }],
      });
    }
    if (path.startsWith('/admin/search')) return Promise.reject(new ApiError('route not found', 404));
    return Promise.reject(new Error('unexpected ' + path));
  });
});

describe('CloudAuditPage (story C5)', () => {
  it('renders the served audit fields, newest entry first', async () => {
    renderPage();
    expect(await screen.findByText('admin-1')).toBeInTheDocument();
    expect(screen.getByText(/Chain 84532/)).toBeInTheDocument();
    expect(screen.getByText(/1\.00 USD/)).toBeInTheDocument();
    expect(get).toHaveBeenCalledWith('/admin/audit-log?limit=100');
  });

  it('expands a row to every remaining served field, with null old values shown as not set before', async () => {
    renderPage();
    await screen.findByText('admin-1');
    fireEvent.click(screen.getByRole('button', { name: 'Show details' }));
    expect(screen.getByText('0x1111111111111111111111111111111111111111')).toBeInTheDocument();
    expect(screen.getByText('0x2222222222222222222222222222222222222222')).toBeInTheDocument();
    expect(screen.getByText('100 bps → 120 bps')).toBeInTheDocument();
    expect(screen.getByText('Not set before → 200 bps')).toBeInTheDocument();
    expect(screen.getByText('Weekly review')).toBeInTheDocument();
  });

  it('follows the Worker cursor to the next page and back', async () => {
    renderPage();
    await screen.findByText('admin-1');
    fireEvent.click(screen.getByRole('button', { name: 'Next page' }));
    expect(await screen.findByText('admin-2')).toBeInTheDocument();
    expect(get).toHaveBeenCalledWith('/admin/audit-log?limit=100&cursor=42');
    expect(screen.queryByText('No reason recorded')).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Previous page' }));
    expect(await screen.findByText('admin-1')).toBeInTheDocument();
  });

  it('shows the empty state when no change has been recorded', async () => {
    get.mockImplementation((path: string) =>
      path.startsWith('/admin/audit-log')
        ? Promise.resolve({ auditLogs: [], nextCursor: null })
        : Promise.reject(new Error('unexpected ' + path)),
    );
    renderPage();
    expect(await screen.findByText(/No fee policy change has been recorded yet/)).toBeInTheDocument();
  });

  it('shows a refused list read with the server’s own message', async () => {
    get.mockRejectedValue(new ApiError('admin credential invalid', 401));
    renderPage();
    expect(await screen.findByRole('alert')).toHaveTextContent('admin credential invalid');
  });

  it('runs a search through the cloud search route shape and renders its hits', async () => {
    renderPage();
    await screen.findByText('admin-1');
    fireEvent.change(screen.getByLabelText('Search words'), { target: { value: 'weekly' } });
    fireEvent.click(screen.getByRole('button', { name: 'Search' }));
    expect(await screen.findByText('policy.update')).toBeInTheDocument();
    expect(screen.getByText('weekly fee change')).toBeInTheDocument();
    expect(get).toHaveBeenCalledWith('/admin/search?q=weekly');
  });

  it('surfaces the search route’s own error and shows no fake results when it is not deployed', async () => {
    renderPage();
    await screen.findByText('admin-1');
    fireEvent.change(screen.getByLabelText('Search words'), { target: { value: 'missing' } });
    fireEvent.click(screen.getByRole('button', { name: 'Search' }));
    expect(await screen.findByText(/The cloud could not run that search: route not found/)).toBeInTheDocument();
    expect(screen.getByText(/Until that route is deployed on this cloud/)).toBeInTheDocument();
    expect(screen.queryByText(/No audit entry matches that search/)).not.toBeInTheDocument();
    // The plain list still works in full while search is undeployed.
    expect(screen.getByText('admin-1')).toBeInTheDocument();
  });
});
