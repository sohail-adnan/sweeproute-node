import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { render, screen } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { beforeEach, describe, expect, it, vi, type Mock } from 'vitest';
import { ApiError, api } from '../lib/api/client';
import { CloudOperatorsPage } from './cloud-operators-page';

vi.mock('../lib/api/client', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../lib/api/client')>();
  return { ...actual, api: { get: vi.fn(), post: vi.fn(), put: vi.fn(), delete: vi.fn() } };
});

const get = api.get as unknown as Mock;

function renderPage() {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={queryClient}>
      <MemoryRouter>
        <CloudOperatorsPage />
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

const OPERATOR = {
  id: '0x1111111111111111111111111111111111111111',
  name: 'North operator',
  operatorCollector: '0x1111111111111111111111111111111111111111',
  status: 'active',
  policyEpoch: 7,
  createdAt: '2026-12-31T12:00:00.000Z',
};

beforeEach(() => {
  vi.clearAllMocks();
});

describe('CloudOperatorsPage (story C1)', () => {
  it('loads every cursor page and renders all fields served by the Worker', async () => {
    get.mockImplementation((path: string) => {
      if (path === '/admin/operators?limit=500') {
        return Promise.resolve({
          operators: [OPERATOR],
          nextCursor: `${OPERATOR.createdAt}|${OPERATOR.id}`,
        });
      }
      if (
        path ===
        `/admin/operators?limit=500&cursor=${encodeURIComponent(`${OPERATOR.createdAt}|${OPERATOR.id}`)}`
      ) {
        return Promise.resolve({
          operators: [{ ...OPERATOR, id: 'operator-2', name: 'South operator', policyEpoch: 2 }],
          nextCursor: null,
        });
      }
      return Promise.reject(new Error('unexpected ' + path));
    });

    renderPage();
    expect(await screen.findByText('North operator')).toBeInTheDocument();
    expect(screen.getByText('South operator')).toBeInTheDocument();
    expect(screen.getByText('Operator ID: 0x1111111111111111111111111111111111111111')).toBeInTheDocument();
    expect(screen.getAllByText(OPERATOR.operatorCollector)).toHaveLength(2);
    expect(screen.getAllByText('active')).toHaveLength(2);
    expect(screen.getByText('7')).toBeInTheDocument();
    expect(screen.getAllByText(OPERATOR.createdAt)).toHaveLength(2);
    expect(screen.getAllByRole('link', { name: 'View operator' })).toHaveLength(2);
    expect(get).toHaveBeenNthCalledWith(1, '/admin/operators?limit=500');
    expect(get).toHaveBeenNthCalledWith(
      2,
      `/admin/operators?limit=500&cursor=${encodeURIComponent(`${OPERATOR.createdAt}|${OPERATOR.id}`)}`,
    );
  });

  it('shows the shared skeleton handoff while the list is loading', () => {
    get.mockReturnValue(new Promise(() => undefined));
    renderPage();
    expect(screen.getByRole('status', { name: 'Loading operators…' })).toHaveAttribute('aria-busy', 'true');
  });

  it('shows an empty state when the Worker returns no operators', async () => {
    get.mockResolvedValueOnce({ operators: [], nextCursor: null });
    renderPage();
    expect(await screen.findByText('No operators have been created yet.')).toBeInTheDocument();
  });

  it('shows the Worker refusal without fabricating records', async () => {
    get.mockRejectedValue(new ApiError('admin credential invalid', 401));
    renderPage();
    expect(await screen.findByRole('alert')).toHaveTextContent('admin credential invalid');
  });

  it('shows a create-operator action', () => {
    get.mockResolvedValue({ operators: [], nextCursor: null });
    renderPage();
    expect(screen.getByRole('button', { name: 'Create operator' })).toBeInTheDocument();
  });
});
