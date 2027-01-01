import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { render, screen } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { beforeEach, describe, expect, it, vi, type Mock } from 'vitest';
import { ApiError, api } from '../lib/api/client';
import { CloudOperatorDetailPage } from './cloud-operator-detail-page';

vi.mock('../lib/api/client', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../lib/api/client')>();
  return { ...actual, api: { get: vi.fn(), post: vi.fn(), put: vi.fn(), delete: vi.fn() } };
});

const get = api.get as unknown as Mock;
const OPERATOR = {
  id: 'op-1',
  name: 'North operator',
  operatorCollector: '0x1111111111111111111111111111111111111111',
  status: 'active',
  policyEpoch: 12,
  createdAt: '2026-12-31T12:00:00.000Z',
};

function renderPage() {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={queryClient}>
      <MemoryRouter initialEntries={['/operators/op-1']}>
        <Routes>
          <Route path="/operators/:id" element={<CloudOperatorDetailPage />} />
        </Routes>
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

beforeEach(() => {
  vi.clearAllMocks();
  get.mockResolvedValue({ operators: [OPERATOR], nextCursor: null });
});

describe('CloudOperatorDetailPage (story C1)', () => {
  it('resolves the URL id against the complete collection because no detail route exists', async () => {
    renderPage();
    expect(await screen.findByText('North operator')).toBeInTheDocument();
    expect(screen.getByText('Operator ID: op-1')).toBeInTheDocument();
    expect(screen.getByText(OPERATOR.operatorCollector)).toBeInTheDocument();
    expect(screen.getByText('12')).toBeInTheDocument();
    expect(screen.getByText(OPERATOR.createdAt)).toBeInTheDocument();
    expect(screen.getByText(/no GET \/admin\/operators\/\{id\} route/i)).toBeInTheDocument();
    expect(get).toHaveBeenCalledWith('/admin/operators?limit=500');
  });

  it('shows a not-found state for an id the Worker list did not serve', async () => {
    get.mockResolvedValueOnce({ operators: [], nextCursor: null });
    renderPage();
    expect(
      await screen.findByText('The operator ID is not present in the cloud’s operator list.'),
    ).toBeInTheDocument();
  });

  it('shows the Worker refusal when the collection cannot be read', async () => {
    get.mockRejectedValueOnce(new ApiError('admin credential invalid', 401));
    renderPage();
    expect(await screen.findByRole('alert')).toHaveTextContent('admin credential invalid');
  });

  it('shows a skeleton handoff while the operator collection is loading', () => {
    get.mockReturnValue(new Promise(() => undefined));
    renderPage();
    expect(screen.getByRole('status', { name: 'Loading operators…' })).toHaveAttribute('aria-busy', 'true');
  });
});
