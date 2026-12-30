import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { beforeEach, describe, expect, it, vi, type Mock } from 'vitest';
import { ApiError, api } from '../lib/api/client';
import { CloudPage } from './cloud-page';

// The rendered behaviour is the retired pageCloud(): the connection
// lines, the announced fee wallet changes as recorded, and the veto
// form posting the network and change numbers.
vi.mock('../lib/api/client', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../lib/api/client')>();
  return { ...actual, api: { get: vi.fn(), post: vi.fn(), put: vi.fn() } };
});

const get = api.get as unknown as Mock;
const post = api.post as unknown as Mock;

function renderCloud() {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={queryClient}>
      <MemoryRouter initialEntries={['/cloud']}>
        <Routes>
          <Route path="/cloud" element={<CloudPage />} />
        </Routes>
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

beforeEach(() => {
  vi.clearAllMocks();
  get.mockImplementation((path: string) => {
    if (path === '/api/cloud/status') {
      return Promise.resolve({
        healthy: true,
        mode: 'connected',
        activeEndpoint: 'https://cloud.example',
        endpoints: ['https://cloud.example'],
      });
    }
    if (path === '/api/platform-collector/audit') {
      return Promise.resolve({
        entries: [{ event: 'collector_change_announced', chainId: 84532, epoch: 3 }],
      });
    }
    return Promise.reject(new Error('unexpected ' + path));
  });
  post.mockResolvedValue({ vetoed: true, chainId: 84532, epoch: 3 });
});

describe('CloudPage', () => {
  it('renders the connected lines and the audit entry as recorded', async () => {
    renderCloud();
    expect(await screen.findByText('Cloud connected.')).toBeInTheDocument();
    expect(screen.getByText('Live')).toBeInTheDocument();
    expect(screen.getByText('connected')).toBeInTheDocument();
    expect(screen.getByText('https://cloud.example')).toBeInTheDocument();
    expect(await screen.findByText('collector change announced')).toBeInTheDocument();
    expect(
      screen.getByText('{"event":"collector_change_announced","chainId":84532,"epoch":3}'),
    ).toBeInTheDocument();
  });

  it('shows the standalone line and the no-changes note', async () => {
    get.mockImplementation((path: string) => {
      if (path === '/api/cloud/status') {
        return Promise.resolve({ healthy: false, mode: 'standalone', activeEndpoint: null, endpoints: [] });
      }
      if (path === '/api/platform-collector/audit') return Promise.resolve({ entries: [] });
      return Promise.reject(new Error('unexpected ' + path));
    });
    renderCloud();
    expect(await screen.findByText('No cloud is set up. This node works alone.')).toBeInTheDocument();
    expect(screen.getByText('Waiting')).toBeInTheDocument();
    expect(screen.getByText('None right now')).toBeInTheDocument();
    expect(
      await screen.findByText('No fee wallet changes have been announced.'),
    ).toBeInTheDocument();
  });

  it('shows the retired fallback line when the audit read fails', async () => {
    get.mockImplementation((path: string) => {
      if (path === '/api/cloud/status') {
        return Promise.resolve({ healthy: false, mode: 'standalone', activeEndpoint: null, endpoints: [] });
      }
      if (path === '/api/platform-collector/audit') {
        return Promise.reject(new ApiError('route not found', 404));
      }
      return Promise.reject(new Error('unexpected ' + path));
    });
    renderCloud();
    expect(
      await screen.findByText(
        'No cloud link is set up on this node, so there are no announced fee wallet changes to show.',
      ),
    ).toBeInTheDocument();
  });

  it('posts the veto with the typed numbers and shows the retired answer', async () => {
    const { container } = renderCloud();
    fireEvent.change(await screen.findByLabelText('Network number'), { target: { value: '84532' } });
    fireEvent.change(screen.getByLabelText('Change number (epoch)'), { target: { value: '3' } });
    const form = Array.from(container.querySelectorAll('form')).find((f) =>
      f.querySelector('[name="epoch"]'),
    ) as HTMLFormElement;
    fireEvent.submit(form);
    await waitFor(() => expect(post).toHaveBeenCalledTimes(1));
    expect(post).toHaveBeenCalledWith('/api/platform-collector/veto', { chainId: 84532, epoch: 3 });
    expect(
      await screen.findByText('Change vetoed. The old fee wallet stays in place.'),
    ).toBeInTheDocument();
  });
});
