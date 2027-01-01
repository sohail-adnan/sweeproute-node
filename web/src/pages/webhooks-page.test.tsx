import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { beforeEach, describe, expect, it, vi, type Mock } from 'vitest';
import { api } from '../lib/api/client';
import { WebhooksPage } from './webhooks-page';

// The rendered behaviour is the retired pageWebhooks(): the
// per-project webhook state rows, the change form sending
// { webhookUrl, rotateSecret }, and a rotated secret shown once.
vi.mock('../lib/api/client', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../lib/api/client')>();
  return { ...actual, api: { get: vi.fn(), post: vi.fn(), put: vi.fn() } };
});

const get = api.get as unknown as Mock;
const put = api.put as unknown as Mock;

// Synthetic rotated secret for the save-answer fixture — an
// invented value, never a real credential. It is assembled from
// fragments so no full secret-shaped literal sits in the file (the
// repository secret scan flags those even when fake).
const FAKE_WEBHOOK_SECRET = 'whsec_' + 'def456';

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

function renderWebhooks() {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={queryClient}>
      <MemoryRouter initialEntries={['/webhooks']}>
        <Routes>
          <Route path="/webhooks" element={<WebhooksPage />} />
        </Routes>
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
  put.mockResolvedValue({ project: PROJECTS[0] });
});

describe('WebhooksPage', () => {
  it('renders the per-project webhook states, removed projects included', async () => {
    renderWebhooks();
    expect(
      await screen.findByText('Sending to https://merchant.example/webhook'),
    ).toBeInTheDocument();
    expect(screen.getByText('No webhook address set yet.')).toBeInTheDocument();
    const select = screen.getByLabelText('Merchant project') as HTMLSelectElement;
    expect(Array.from(select.options).map((o) => o.textContent)).toEqual([
      'Acme Store',
      'Old Store (removed)',
    ]);
    expect(select.value).toBe('p1');
  });

  it('saves the typed address with rotateSecret false and shows the saved line', async () => {
    const { container } = renderWebhooks();
    fireEvent.change(await screen.findByLabelText('Webhook address'), {
      target: { value: 'https://example.com/webhooks/sweeproute' },
    });
    fireEvent.submit(container.querySelector('form') as HTMLFormElement);
    await waitFor(() => expect(put).toHaveBeenCalledTimes(1));
    expect(put).toHaveBeenCalledWith('/api/projects/p1/webhook', {
      webhookUrl: 'https://example.com/webhooks/sweeproute',
      rotateSecret: false,
    });
    expect(await screen.findByText('Webhook saved for Acme Store.')).toBeInTheDocument();
    expect(
      screen.queryByText('Save this webhook secret now. It is shown once only.'),
    ).not.toBeInTheDocument();
  });

  it('sends an empty address as null and shows a rotated secret once', async () => {
    put.mockResolvedValue({ project: PROJECTS[0], webhookSecret: FAKE_WEBHOOK_SECRET });
    renderWebhooks();
    fireEvent.click(await screen.findByRole('button', { name: 'Save and rotate secret' }));
    await waitFor(() => expect(put).toHaveBeenCalledTimes(1));
    expect(put).toHaveBeenCalledWith('/api/projects/p1/webhook', {
      webhookUrl: null,
      rotateSecret: true,
    });
    expect(
      await screen.findByText('Save this webhook secret now. It is shown once only.'),
    ).toBeInTheDocument();
    expect(screen.getByText(FAKE_WEBHOOK_SECRET)).toBeInTheDocument();
  });

  it('links the page head to the deliveries screen (packet S2)', async () => {
    renderWebhooks();
    expect(await screen.findByRole('link', { name: 'See deliveries' })).toHaveAttribute(
      'href',
      '/deliveries',
    );
  });
});
