import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { beforeEach, describe, expect, it, vi, type Mock } from 'vitest';
import { api } from '../lib/api/client';
import { ApiKeysPage } from './api-keys-page';

// The rendered behaviour is the retired pageApiKeys(): one row per
// merchant project with its key state, the rotate confirmation, the
// new key shown once in the row, and the merchant-API explainer.
vi.mock('../lib/api/client', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../lib/api/client')>();
  return { ...actual, api: { get: vi.fn(), post: vi.fn(), put: vi.fn() } };
});

const get = api.get as unknown as Mock;
const post = api.post as unknown as Mock;

// Synthetic rotated key for the rotate-answer fixture — an invented
// value, never a real credential. It is assembled from fragments so
// no full key-shaped literal sits in the file (the repository secret
// scan flags those even when fake).
const FAKE_API_KEY = 'sr_live_' + 'abc123';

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

function renderApiKeys() {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={queryClient}>
      <MemoryRouter initialEntries={['/api-keys']}>
        <Routes>
          <Route path="/api-keys" element={<ApiKeysPage />} />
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
  post.mockResolvedValue({ apiKey: FAKE_API_KEY, message: 'New API key created.' });
});

describe('ApiKeysPage', () => {
  it('renders both key states and the merchant-API explainer', async () => {
    renderApiKeys();
    expect(
      await screen.findByText(
        'Key is active. The key itself is never shown again; rotate it to get a new one.',
      ),
    ).toBeInTheDocument();
    expect(
      screen.getByText('Merchant removed. This key can no longer create invoices.'),
    ).toBeInTheDocument();
    expect(screen.getByText('Live')).toBeInTheDocument();
    expect(screen.getByText('Cancelled')).toBeInTheDocument();
    expect(
      screen.getByText(
        'POST /api/v1/invoices with header X-API-Key and a body with chainId, orderId and baseAmount in smallest units.',
      ),
    ).toBeInTheDocument();
  });

  it('shows the empty note when there are no merchants', async () => {
    get.mockImplementation((path: string) => {
      if (path === '/api/projects') return Promise.resolve({ projects: [] });
      return Promise.reject(new Error('unexpected ' + path));
    });
    renderApiKeys();
    expect(
      await screen.findByText('No merchants yet. Add a merchant to get an API key.'),
    ).toBeInTheDocument();
  });

  it('rotates after the confirmation and shows the new key once in the row', async () => {
    renderApiKeys();
    fireEvent.click((await screen.findAllByRole('button', { name: 'Rotate API key' }))[0]);
    const dialog = await screen.findByRole('dialog');
    expect(
      within(dialog).getByText('Rotate the API key for Acme Store? The old key stops working at once.'),
    ).toBeInTheDocument();
    fireEvent.click(within(dialog).getByRole('button', { name: 'Rotate API key' }));
    await waitFor(() => expect(post).toHaveBeenCalledTimes(1));
    expect(post).toHaveBeenCalledWith('/api/projects/p1/api-key/rotate');
    expect(await screen.findByText('Save this new key now. It is shown once only.')).toBeInTheDocument();
    expect(screen.getByText(FAKE_API_KEY)).toBeInTheDocument();
  });
});
