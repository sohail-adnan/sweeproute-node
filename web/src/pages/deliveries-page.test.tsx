import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { beforeEach, describe, expect, it, vi, type Mock } from 'vitest';
import { api } from '../lib/api/client';
import { DeliveriesPage } from './deliveries-page';

// The rendered behaviour is the retired pageDeliveries(): the event
// and project title, the tries line with the last reply code and
// last problem, the status badge, and Retry on failed rows only.
vi.mock('../lib/api/client', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../lib/api/client')>();
  return { ...actual, api: { get: vi.fn(), post: vi.fn(), put: vi.fn() } };
});

const get = api.get as unknown as Mock;
const post = api.post as unknown as Mock;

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
];

const DELIVERIES = [
  {
    id: 'd1',
    projectId: 'p1',
    eventType: 'payment_complete',
    attempts: 3,
    status: 'failed',
    lastHttpStatus: 500,
    lastError: 'connection refused',
  },
  {
    id: 'd2',
    projectId: 'p-unknown',
    eventType: 'payment_complete',
    attempts: 1,
    status: 'delivered',
    lastHttpStatus: 200,
    lastError: null,
  },
];

function renderDeliveries() {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={queryClient}>
      <MemoryRouter initialEntries={['/deliveries']}>
        <Routes>
          <Route path="/deliveries" element={<DeliveriesPage />} />
        </Routes>
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

beforeEach(() => {
  vi.clearAllMocks();
  get.mockImplementation((path: string) => {
    if (path === '/api/webhooks/deliveries') return Promise.resolve({ deliveries: DELIVERIES });
    if (path === '/api/projects') return Promise.resolve({ projects: PROJECTS });
    return Promise.reject(new Error('unexpected ' + path));
  });
  post.mockResolvedValue({});
});

describe('DeliveriesPage', () => {
  it('renders the rows word for word, with Retry only on the failed row', async () => {
    renderDeliveries();
    expect(await screen.findByText('payment complete for Acme Store')).toBeInTheDocument();
    expect(
      screen.getByText('Tries: 3. Last reply code 500. Last problem: connection refused'),
    ).toBeInTheDocument();
    expect(screen.getByText('Failed')).toBeInTheDocument();
    expect(screen.getByText('payment complete')).toBeInTheDocument();
    expect(screen.getByText('Tries: 1. Last reply code 200.')).toBeInTheDocument();
    expect(screen.getByText('Delivered')).toBeInTheDocument();
    expect(screen.getAllByRole('button', { name: 'Retry delivery' }).length).toBe(1);
  });

  it('links the page head to the webhook settings screen (packet S2)', async () => {
    renderDeliveries();
    expect(await screen.findByRole('link', { name: 'Webhook settings' })).toHaveAttribute(
      'href',
      '/webhooks',
    );
  });

  it('posts the retry for the failed delivery', async () => {
    renderDeliveries();
    fireEvent.click(await screen.findByRole('button', { name: 'Retry delivery' }));
    await waitFor(() => expect(post).toHaveBeenCalledTimes(1));
    expect(post).toHaveBeenCalledWith('/api/webhooks/deliveries/d1/retry');
  });

  it('shows the empty note when no messages were sent yet', async () => {
    get.mockImplementation((path: string) => {
      if (path === '/api/webhooks/deliveries') return Promise.resolve({ deliveries: [] });
      if (path === '/api/projects') return Promise.resolve({ projects: PROJECTS });
      return Promise.reject(new Error('unexpected ' + path));
    });
    renderDeliveries();
    expect(
      await screen.findByText('No webhook messages yet. They appear when an invoice is paid.'),
    ).toBeInTheDocument();
  });
});
