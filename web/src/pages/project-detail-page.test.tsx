import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { render, screen } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { beforeEach, describe, expect, it, vi, type Mock } from 'vitest';
import { api } from '../lib/api/client';
import { ProjectDetailPage } from './project-detail-page';

// Project detail (story N3): the screen reads the one project
// through GET /api/projects/{id} — the tenant-scoped backend route
// that existed since F3 with no screen bound to it — and renders
// the record exactly as served: name and status, wallet, webhook,
// fee payer, markup and the creation time.
vi.mock('../lib/api/client', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../lib/api/client')>();
  return { ...actual, api: { get: vi.fn(), post: vi.fn(), put: vi.fn() } };
});

const get = api.get as unknown as Mock;

const PROJECT = {
  id: 'p1',
  name: 'Acme Store',
  recipientAddress: '0x4444444444444444444444444444444444444444',
  feePayerMode: 'merchant_absorbs',
  webhookUrl: 'https://merchant.example/webhook',
  operatorFeeBps: 200,
  disabledAt: null,
  createdAt: '2026-12-01T10:30:00Z',
};

function renderDetail() {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={queryClient}>
      <MemoryRouter initialEntries={['/projects/p1']}>
        <Routes>
          <Route path="/projects/:id" element={<ProjectDetailPage />} />
        </Routes>
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

beforeEach(() => {
  vi.clearAllMocks();
  get.mockImplementation((path: string) => {
    if (path === '/api/projects/p1') return Promise.resolve({ project: PROJECT });
    return Promise.reject(new Error('unexpected ' + path));
  });
});

describe('ProjectDetailPage', () => {
  it('shows the shared loading line while the project read is pending', () => {
    // The read never resolves: the page stays in the loading state
    // it renders through the shared ReadState — the central loading
    // line, and none of the record yet.
    get.mockImplementation(() => new Promise(() => {}));
    renderDetail();
    expect(screen.getByRole('status', { name: 'Loading' })).toHaveAttribute('aria-busy', 'true');
    expect(screen.queryByText('Acme Store')).not.toBeInTheDocument();
  });

  it('renders the served project record, field for field', async () => {
    renderDetail();
    expect(await screen.findByText('Acme Store')).toBeInTheDocument();
    expect(get).toHaveBeenCalledWith('/api/projects/p1');
    expect(screen.getByText('Live')).toBeInTheDocument();
    expect(screen.getByText('0x4444444444444444444444444444444444444444')).toBeInTheDocument();
    expect(screen.getByText('https://merchant.example/webhook')).toBeInTheDocument();
    expect(screen.getByText('Merchant absorbs the fee')).toBeInTheDocument();
    expect(screen.getByText('2%')).toBeInTheDocument();
    expect(screen.getByText(new Date(PROJECT.createdAt).toLocaleString())).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Back to projects' })).toBeInTheDocument();
  });

  it('shows the webhook as not set and a removed project as cancelled', async () => {
    get.mockImplementation((path: string) => {
      if (path === '/api/projects/p1')
        return Promise.resolve({
          project: { ...PROJECT, webhookUrl: null, disabledAt: '2026-12-20T00:00:00Z' },
        });
      return Promise.reject(new Error('unexpected ' + path));
    });
    renderDetail();
    expect(await screen.findByText('Acme Store')).toBeInTheDocument();
    expect(screen.getByText('not set')).toBeInTheDocument();
    expect(screen.getByText('Cancelled')).toBeInTheDocument();
  });

  it('shows the refusal with the server’s own message when the read is refused', async () => {
    get.mockImplementation(() => Promise.reject(new Error('project not found')));
    renderDetail();
    expect(
      await screen.findByText('This project could not be loaded. The node said: project not found'),
    ).toBeInTheDocument();
  });
});
