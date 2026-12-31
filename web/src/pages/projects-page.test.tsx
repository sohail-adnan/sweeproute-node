import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { render, screen } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { beforeEach, describe, expect, it, vi, type Mock } from 'vitest';
import { api } from '../lib/api/client';
import { ProjectsPage } from './projects-page';

// The rendered behaviour is the retired pageProjects(): one ledger
// row per project with wallet and webhook, the status badge, and
// the Create project and Sweep settings buttons under the list.
vi.mock('../lib/api/client', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../lib/api/client')>();
  return { ...actual, api: { get: vi.fn(), post: vi.fn(), put: vi.fn() } };
});

const get = api.get as unknown as Mock;

const PROJECTS = [
  {
    id: 'p1',
    name: 'Acme Store',
    recipientAddress: '0x4444444444444444444444444444444444444444',
    feePayerMode: 'merchant_absorbs',
    webhookUrl: 'https://merchant.example/webhook',
    operatorFeeBps: 200,
    disabledAt: null,
  },
  {
    id: 'p2',
    name: 'Old Store',
    recipientAddress: '0x5555555555555555555555555555555555555555',
    feePayerMode: 'customer_pays',
    webhookUrl: null,
    operatorFeeBps: 0,
    disabledAt: '2026-12-01T00:00:00Z',
  },
];

function renderProjects() {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={queryClient}>
      <MemoryRouter>
        <ProjectsPage />
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

beforeEach(() => {
  vi.clearAllMocks();
  get.mockImplementation((path: string) => {
    if (path === '/api/projects') return Promise.resolve({ projects: PROJECTS });
    return Promise.reject(new Error('unexpected ' + path));
  });
});

describe('ProjectsPage', () => {
  it('renders the retired rows with wallet, webhook and status', async () => {
    renderProjects();
    expect(await screen.findByText('Acme Store')).toBeInTheDocument();
    expect(
      screen.getByText('Wallet 0x4444444444444444444444444444444444444444. Webhook: https://merchant.example/webhook.'),
    ).toBeInTheDocument();
    expect(screen.getByText('Old Store')).toBeInTheDocument();
    expect(
      screen.getByText('Wallet 0x5555555555555555555555555555555555555555. Webhook: not set.'),
    ).toBeInTheDocument();
    expect(screen.getByText('Live')).toBeInTheDocument();
    expect(screen.getByText('Cancelled')).toBeInTheDocument();
    expect(screen.getAllByRole('button', { name: 'View project' })).toHaveLength(2);
    expect(screen.getByRole('button', { name: 'Create project' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Sweep settings' })).toBeInTheDocument();
  });

  it('shows the empty note when there are no projects', async () => {
    get.mockImplementation((path: string) => {
      if (path === '/api/projects') return Promise.resolve({ projects: [] });
      return Promise.reject(new Error('unexpected ' + path));
    });
    renderProjects();
    expect(await screen.findByText('No projects yet. Create your first project.')).toBeInTheDocument();
  });
});
