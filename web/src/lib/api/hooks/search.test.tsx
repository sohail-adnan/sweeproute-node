import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { act, renderHook, waitFor } from '@testing-library/react';
import type { ReactNode } from 'react';
import { beforeEach, describe, expect, it, vi, type Mock } from 'vitest';
import { api } from '../client';
import type { SearchResult } from '../types';
import { filterBySearch, useMerchantSearch } from './merchant-search';
import { useSearch } from './search';

vi.mock('../client', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../client')>();
  return { ...actual, api: { ...actual.api, get: vi.fn() } };
});

const get = api.get as unknown as Mock;

beforeEach(() => {
  get.mockReset();
});

function wrapper({ children }: { children: ReactNode }) {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return <QueryClientProvider client={queryClient}>{children}</QueryClientProvider>;
}

describe('merchant-data search', () => {
  it('requests the shared endpoint with encoded query and optional project scope', async () => {
    get.mockResolvedValue({ results: [] });
    const { result } = renderHook(() => useSearch('  order 42 ', 'project/1'), { wrapper });

    await waitFor(() => expect(result.current.isSuccess).toBe(true));
    expect(get).toHaveBeenCalledWith('/api/search?q=order+42&scope=project%2F1');
  });

  it('does not request the endpoint for an empty query', () => {
    const { result } = renderHook(() => useSearch('  '), { wrapper });
    expect(result.current.fetchStatus).toBe('idle');
    expect(get).not.toHaveBeenCalled();
  });

  it('uses served Casbin permissions rather than a role check', async () => {
    get.mockImplementation((path: string) => {
      if (path === '/api/rbac/me') {
        return Promise.resolve({
          role: 'viewer',
          permissions: [{ resource: 'project', action: 'read' }],
        });
      }
      if (path.startsWith('/api/search?')) return Promise.resolve({ results: [] });
      return Promise.reject(new Error('unexpected ' + path));
    });
    const { result } = renderHook(
      () => useMerchantSearch({ resource: 'project', action: 'read' }),
      { wrapper },
    );

    await waitFor(() => expect(result.current.canSearch).toBe(true));
    act(() => result.current.setQuery('Acme'));
    await waitFor(() => expect(get).toHaveBeenCalledWith('/api/search?q=Acme'));
  });

  it('filters existing rows by kind and document ID without changing row order', () => {
    const rows = [{ id: 'p2' }, { id: 'p1' }];
    const results: SearchResult[] = [
      { docId: 'p1', merchantDomain: 'merchant', kind: 'project', title: 'P1', body: '', score: 1 },
      { docId: 'pay-1', merchantDomain: 'merchant', kind: 'payment', title: 'Payment', body: '', score: 1 },
    ];
    expect(
      filterBySearch(
        rows,
        {
          query: 'store',
          setQuery: () => {},
          canSearch: true,
          hasQuery: true,
          results,
          isLoading: false,
          isError: false,
        },
        'project',
      ),
    ).toEqual([{ id: 'p1' }]);
  });
});
