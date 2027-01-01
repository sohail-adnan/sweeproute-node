import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { beforeEach, describe, expect, it, vi, type Mock } from 'vitest';
import { api, ApiError } from '../lib/api/client';
import { MerchantFormPage } from './merchant-form-page';
import { MerchantsPage } from './merchants-page';

// The rendered behaviour is the retired pageMerchants(): one row
// per project with the wallet, fee mode, markup and commission
// lines, the Remove / Make active actions, and the server's answer
// kept readable under the row after an action.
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

const PAYMENTS = [
  { id: 'pay-1', projectId: 'p1', status: 'complete', operatorFee: '200000', tokenDecimals: 6 },
  { id: 'pay-2', projectId: 'p1', status: 'complete', operatorFee: 'not-a-number', tokenDecimals: 6 },
  { id: 'pay-3', projectId: 'p1', status: 'pending', operatorFee: '900000', tokenDecimals: 6 },
];

function renderMerchants() {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={queryClient}>
      <MemoryRouter>
        <MerchantsPage />
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

beforeEach(() => {
  vi.clearAllMocks();
  get.mockImplementation((path: string) => {
    if (path === '/api/projects') return Promise.resolve({ projects: PROJECTS });
    if (path === '/api/payments') return Promise.resolve({ payments: PAYMENTS });
    return Promise.reject(new Error('unexpected ' + path));
  });
});

describe('MerchantsPage', () => {
  it('renders the retired rows: wallet, fee mode, markup and commission', async () => {
    renderMerchants();
    expect(await screen.findByText('Acme Store')).toBeInTheDocument();
    expect(screen.getByText('Wallet 0x4444444444444444444444444444444444444444')).toBeInTheDocument();
    // Only the fully paid, numeric operator fees count: 0.20.
    expect(
      screen.getByText('Merchant absorbs the fee. Your markup is 2%. Operator commission so far: 0.20.'),
    ).toBeInTheDocument();
    expect(screen.getByText('Old Store')).toBeInTheDocument();
    expect(
      screen.getByText('Customer pays the fee. Your markup is 0%. Operator commission so far: Unavailable.'),
    ).toBeInTheDocument();
    expect(screen.getByText('Live')).toBeInTheDocument();
    expect(screen.getByText('Cancelled')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Remove merchant' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Make active again' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Add merchant' })).toBeInTheDocument();
  });

  it('links each row to that row\u2019s project detail screen (packet S2)', async () => {
    renderMerchants();
    expect(await screen.findByText('Acme Store')).toBeInTheDocument();
    const links = screen.getAllByRole('link', { name: 'View project' });
    expect(links.map((link) => link.getAttribute('href'))).toEqual([
      '/projects/p1',
      '/projects/p2',
    ]);
  });

  it('asks before removing, and does nothing when the operator keeps the merchant', async () => {
    renderMerchants();
    fireEvent.click(await screen.findByRole('button', { name: 'Remove merchant' }));
    const dialog = await screen.findByRole('dialog');
    expect(
      within(dialog).getByText(
        'Remove Acme Store? New invoices stop. Nothing is deleted. Old paid deposits still sweep to the merchant wallet.',
      ),
    ).toBeInTheDocument();
    fireEvent.click(within(dialog).getByRole('button', { name: 'Keep merchant' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(post).not.toHaveBeenCalled();
  });

  it('removes on confirm and keeps the server answer under the row', async () => {
    post.mockResolvedValue({
      project: PROJECTS[0],
      openDeposits: 1,
      paidDeposits: 2,
      message:
        'Merchant removed. New invoices are stopped and the API key no longer creates invoices. Nothing was deleted: 1 open invoice(s) keep their record and 2 paid deposit(s) still sweep to the merchant wallet.',
    });
    renderMerchants();
    fireEvent.click(await screen.findByRole('button', { name: 'Remove merchant' }));
    const dialog = await screen.findByRole('dialog');
    fireEvent.click(within(dialog).getByRole('button', { name: 'Remove merchant' }));
    await waitFor(() => expect(post).toHaveBeenCalledWith('/api/projects/p1/disable'));
    expect(await screen.findByText(/Merchant removed\. New invoices are stopped/)).toBeInTheDocument();
  });

  it('makes a removed merchant active again and shows the server answer', async () => {
    post.mockResolvedValue({
      project: PROJECTS[1],
      openDeposits: 0,
      paidDeposits: 0,
      message: 'Merchant is active again. New invoices are allowed.',
    });
    renderMerchants();
    fireEvent.click(await screen.findByRole('button', { name: 'Make active again' }));
    await waitFor(() => expect(post).toHaveBeenCalledWith('/api/projects/p2/enable'));
    expect(await screen.findByText('Merchant is active again. New invoices are allowed.')).toBeInTheDocument();
  });

  it('shows the empty note when there are no merchants', async () => {
    get.mockImplementation((path: string) => {
      if (path === '/api/projects') return Promise.resolve({ projects: [] });
      if (path === '/api/payments') return Promise.resolve({ payments: [] });
      return Promise.reject(new Error('unexpected ' + path));
    });
    renderMerchants();
    expect(
      await screen.findByText('No merchants yet. Add your first merchant to start taking payments.'),
    ).toBeInTheDocument();
  });
});

function renderAddMerchant() {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={queryClient}>
      <MemoryRouter>
        <MerchantFormPage pageId="add-merchant" />
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

describe('MerchantFormPage (add-merchant -> POST /api/merchants)', () => {
  it('posts ProvisionMerchantRequest to /api/merchants and shows the one-time API key', async () => {
    get.mockImplementation((path: string) => {
      if (path === '/api/rbac/me') {
        return Promise.resolve({ role: 'operator_admin', permissions: [{ resource: 'merchant', action: 'create' }] });
      }
      return Promise.reject(new Error('unexpected ' + path));
    });
    post.mockResolvedValue({
      tenant: { id: 't1', name: 'Acme Corp', mode: 'merchant' },
      owner: { id: 'u1', email: 'owner@acme.example', role: 'root' },
      project: PROJECTS[0],
      apiKey: 'sr_live_' + 'testkey',
      message: 'Merchant provisioned. Save the API key now; it is shown once.',
    });

    renderAddMerchant();
    fireEvent.change(await screen.findByLabelText('Merchant name'), { target: { value: 'Acme Corp' } });
    fireEvent.change(screen.getByLabelText('Owner email'), { target: { value: 'owner@acme.example' } });
    fireEvent.change(screen.getByLabelText('First project name'), { target: { value: 'Acme Store' } });
    fireEvent.change(screen.getByLabelText('Merchant wallet address'), {
      target: { value: '0x4444444444444444444444444444444444444444' },
    });
    fireEvent.click(screen.getByRole('button', { name: 'Add merchant' }));

    await waitFor(() =>
      expect(post).toHaveBeenCalledWith('/api/merchants', {
        name: 'Acme Corp',
        ownerEmail: 'owner@acme.example',
        projectName: 'Acme Store',
        recipientAddress: '0x4444444444444444444444444444444444444444',
      }),
    );
    expect(await screen.findByText('API key: sr_live_' + 'testkey')).toBeInTheDocument();
    expect(screen.getByText('Merchant provisioned. Save the API key now; it is shown once.')).toBeInTheDocument();
  });

  it('surfaces served errors from POST /api/merchants', async () => {
    get.mockImplementation((path: string) => {
      if (path === '/api/rbac/me') {
        return Promise.resolve({ role: 'operator_admin', permissions: [{ resource: 'merchant', action: 'create' }] });
      }
      return Promise.reject(new Error('unexpected ' + path));
    });
    post.mockRejectedValue(new ApiError('email or merchant already exists', 409));

    renderAddMerchant();
    fireEvent.change(await screen.findByLabelText('Merchant name'), { target: { value: 'Acme Corp' } });
    fireEvent.change(screen.getByLabelText('Owner email'), { target: { value: 'owner@acme.example' } });
    fireEvent.change(screen.getByLabelText('First project name'), { target: { value: 'Acme Store' } });
    fireEvent.change(screen.getByLabelText('Merchant wallet address'), {
      target: { value: '0x4444444444444444444444444444444444444444' },
    });
    fireEvent.click(screen.getByRole('button', { name: 'Add merchant' }));

    expect(await screen.findByText('email or merchant already exists')).toBeInTheDocument();
  });

  it('gates the add-merchant form on served merchant:create permission', async () => {
    get.mockImplementation((path: string) => {
      if (path === '/api/rbac/me') {
        return Promise.resolve({ role: 'viewer', permissions: [] });
      }
      return Promise.reject(new Error('unexpected ' + path));
    });

    renderAddMerchant();
    expect(
      await screen.findByText('Your current Casbin permissions do not allow creating merchants or projects.'),
    ).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Add merchant' })).not.toBeInTheDocument();
  });
});
