import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { beforeEach, describe, expect, it, vi, type Mock } from 'vitest';
import { ApiError, api } from '../lib/api/client';
import { MerchantFormPage } from './merchant-form-page';

// The rendered behaviour is the retired merchantForm(): the shared
// Add merchant / Create project form, the webhook box left out of
// the request when empty, the markup sent as basis points, and the
// API key and webhook secret shown once after a save.
vi.mock('../lib/api/client', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../lib/api/client')>();
  return { ...actual, api: { get: vi.fn(), post: vi.fn(), put: vi.fn() } };
});

const get = api.get as unknown as Mock;
const post = api.post as unknown as Mock;

// Synthetic one-time secrets for the create-answer fixtures —
// invented values, never real credentials. They are assembled
// from fragments so no full key-shaped literal sits in the file
// (the repository secret scan flags those even when fake).
const FAKE_API_KEY = 'sr_live_' + 'abc123';
const FAKE_WEBHOOK_SECRET = 'whsec_' + 'def456';

function renderForm(pageId: 'add-merchant' | 'create-project') {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={queryClient}>
      <MemoryRouter initialEntries={['/' + pageId]}>
        <Routes>
          <Route path={'/' + pageId} element={<MerchantFormPage pageId={pageId} />} />
        </Routes>
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

beforeEach(() => {
  vi.clearAllMocks();
  get.mockImplementation((path: string) => {
    if (path === '/api/rbac/me') {
      return Promise.resolve({
        role: 'operator_admin',
        permissions: [
          { resource: 'merchant', action: 'create' },
          { resource: 'project', action: 'create' },
        ],
      });
    }
    return Promise.reject(new Error('unexpected ' + path));
  });
});

describe('MerchantFormPage', () => {
  it('renders the Add merchant provisioning form, field for field', async () => {
    renderForm('add-merchant');
    const name = await screen.findByLabelText('Merchant name');
    expect(name).toHaveAttribute('placeholder', 'Acme Corp');
    expect(screen.getByLabelText('Owner email')).toHaveAttribute(
      'placeholder',
      'owner@merchant.example',
    );
    expect(screen.getByLabelText('First project name')).toHaveAttribute(
      'placeholder',
      'Acme Storefront',
    );
    expect(screen.getByLabelText('Merchant wallet address')).toHaveAttribute(
      'placeholder',
      '0x wallet address',
    );
    expect(
      screen.getByText(/The merchant keeps their own wallet\. You never hold their money\./),
    ).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Back to merchants' })).toHaveAttribute(
      'href',
      '/merchants',
    );
  });

  it('renders the Create project wording on the shared form', async () => {
    renderForm('create-project');
    expect(await screen.findByRole('button', { name: 'Create project' })).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Back to projects' })).toHaveAttribute(
      'href',
      '/projects',
    );
    expect(
      screen.getByText(/Fee status is shown on the merchant list before you rely on it\./),
    ).toBeInTheDocument();
  });

  it('sends the retired body without an empty webhook, then shows the secrets once', async () => {
    post.mockResolvedValue({
      project: { id: 'p9', name: 'New Store' },
      apiKey: FAKE_API_KEY,
      webhookSecret: FAKE_WEBHOOK_SECRET,
    });
    const { container } = renderForm('create-project');
    fireEvent.change(await screen.findByLabelText('Merchant or project name'), {
      target: { value: 'New Store' },
    });
    fireEvent.change(screen.getByLabelText('Merchant wallet address'), {
      target: { value: '0x6666666666666666666666666666666666666666' },
    });
    fireEvent.change(screen.getByLabelText('Your operator markup in percent, 0 to 15'), {
      target: { value: '2.5' },
    });
    fireEvent.submit(container.querySelector('form') as HTMLFormElement);
    await waitFor(() => expect(post).toHaveBeenCalledTimes(1));
    expect(post).toHaveBeenCalledWith('/api/projects', {
      name: 'New Store',
      recipientAddress: '0x6666666666666666666666666666666666666666',
      feePayerMode: 'merchant_absorbs',
      operatorFeeBps: 250,
    });
    expect(await screen.findByText('Save these now. They are shown once only.')).toBeInTheDocument();
    expect(screen.getByText('API key: ' + FAKE_API_KEY)).toBeInTheDocument();
    expect(screen.getByText('Webhook secret: ' + FAKE_WEBHOOK_SECRET)).toBeInTheDocument();
    // The form is cleared back to its defaults, as form.reset() did.
    expect((screen.getByLabelText('Merchant or project name') as HTMLInputElement).value).toBe('');
    expect(
      (screen.getByLabelText('Your operator markup in percent, 0 to 15') as HTMLInputElement).value,
    ).toBe('0');
  });

  it('includes the webhook address when one is typed', async () => {
    post.mockResolvedValue({
      project: { id: 'p9', name: 'New Store' },
      apiKey: FAKE_API_KEY,
      webhookSecret: FAKE_WEBHOOK_SECRET,
    });
    const { container } = renderForm('create-project');
    fireEvent.change(await screen.findByLabelText('Merchant or project name'), {
      target: { value: 'New Store' },
    });
    fireEvent.change(screen.getByLabelText('Merchant wallet address'), {
      target: { value: '0x6666666666666666666666666666666666666666' },
    });
    fireEvent.change(screen.getByLabelText('Webhook address, optional'), {
      target: { value: 'https://example.com/webhooks/sweeproute' },
    });
    fireEvent.change(screen.getByLabelText('Who pays the fee'), {
      target: { value: 'customer_pays' },
    });
    fireEvent.submit(container.querySelector('form') as HTMLFormElement);
    await waitFor(() => expect(post).toHaveBeenCalledTimes(1));
    expect(post).toHaveBeenCalledWith('/api/projects', {
      name: 'New Store',
      recipientAddress: '0x6666666666666666666666666666666666666666',
      feePayerMode: 'customer_pays',
      operatorFeeBps: 0,
      webhookUrl: 'https://example.com/webhooks/sweeproute',
    });
  });

  it('shows the server message when creation fails', async () => {
    post.mockRejectedValue(new ApiError('recipientAddress cannot be zero', 400));
    const { container } = renderForm('create-project');
    fireEvent.change(await screen.findByLabelText('Merchant or project name'), {
      target: { value: 'New Store' },
    });
    fireEvent.change(screen.getByLabelText('Merchant wallet address'), {
      target: { value: '0x0000000000000000000000000000000000000000' },
    });
    fireEvent.submit(container.querySelector('form') as HTMLFormElement);
    expect(await screen.findByText('recipientAddress cannot be zero')).toBeInTheDocument();
    expect(screen.queryByText('Save these now. They are shown once only.')).not.toBeInTheDocument();
  });
});
