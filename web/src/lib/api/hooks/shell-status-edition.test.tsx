import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { renderHook, waitFor } from '@testing-library/react';
import type { ReactNode } from 'react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { useCloudStatus } from './cloud';
import { useOverview } from './overview';

// C-AUTH Part 2 (cloud issue 246): the shared shell's two
// node-vocabulary status reads — GET /api/cloud/status and
// GET /api/overview — are served by the node and only the node.
// The cloud Worker does not serve either path (they fell through
// to its API-token gate and answered the admin token 401, which
// bounced every cloud sign-in). The editions module mock below
// swaps which config its `edition` export resolves to, the way
// the VITE_EDITION build flag does (the checkout-page.test.tsx
// pattern), and pins each edition: the cloud edition fires
// neither call; the node edition fires both, exactly as before.
const activeEdition = vi.hoisted(() => ({ name: 'node' as 'node' | 'cloud' }));

vi.mock('../../../editions', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../../../editions')>();
  return {
    ...actual,
    get edition() {
      return activeEdition.name === 'cloud' ? actual.cloudEdition : actual.nodeEdition;
    },
  };
});

const fetchMock = vi.fn(async (path: string) => ({
  ok: true,
  status: 200,
  json: async () => (path === '/api/overview' ? { user: { email: 'op@example.test' } } : { healthy: true, mode: 'linked' }),
}));

function wrapper({ children }: { children: ReactNode }) {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return <QueryClientProvider client={queryClient}>{children}</QueryClientProvider>;
}

afterEach(() => {
  vi.unstubAllGlobals();
  fetchMock.mockClear();
  activeEdition.name = 'node';
});

describe('shell status reads by edition (C-AUTH Part 2)', () => {
  it('the cloud edition fires neither the cloud-status nor the overview call', async () => {
    activeEdition.name = 'cloud';
    vi.stubGlobal('fetch', fetchMock);
    const status = renderHook(() => useCloudStatus(), { wrapper });
    const overview = renderHook(() => useOverview(), { wrapper });
    // Disabled queries stay idle: no fetch, no data, no error.
    await waitFor(() => expect(status.result.current.isFetching).toBe(false));
    expect(overview.result.current.isFetching).toBe(false);
    expect(fetchMock).not.toHaveBeenCalled();
    status.unmount();
    overview.unmount();
  });

  it('the node edition fires both calls, exactly as before', async () => {
    activeEdition.name = 'node';
    vi.stubGlobal('fetch', fetchMock);
    const status = renderHook(() => useCloudStatus(), { wrapper });
    const overview = renderHook(() => useOverview(), { wrapper });
    await waitFor(() => expect(status.result.current.isSuccess).toBe(true));
    await waitFor(() => expect(overview.result.current.isSuccess).toBe(true));
    const paths = fetchMock.mock.calls.map((call) => call[0]);
    expect(paths).toContain('/api/cloud/status');
    expect(paths).toContain('/api/overview');
    status.unmount();
    overview.unmount();
  });
});
