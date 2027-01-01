import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { fireEvent, render, screen, within } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { beforeEach, describe, expect, it, vi, type Mock } from 'vitest';
import { api } from '../lib/api/client';
import { ChannelsPage } from './channels-page';

// Channels (story N7): the screen binds the per-merchant
// Gmail routes (operator scope, project scope, and the
// operator's oversight list) and the email outbox read route
// this story adds. The pinned behaviours: while the reads are
// in flight the sections show the shared loading state; the
// operator connection and the oversight list render exactly
// as served; picking a project renders that merchant's own
// connection with its allowlist; a scope the node answers
// with "no gmail connection" renders the honest not-connected
// line, not a load failure; and the outbox rows render their
// delivery state only — no row carries a params field, so no
// reset token can appear on this screen.
vi.mock('../lib/api/client', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../lib/api/client')>();
  return { ...actual, api: { get: vi.fn(), post: vi.fn(), put: vi.fn() } };
});

const get = api.get as unknown as Mock;
const post = api.post as unknown as Mock;
const put = api.put as unknown as Mock;

const PROJECTS = {
  projects: [
    {
      id: 'p1',
      name: 'Acme Store',
      recipientAddress: '0x4444444444444444444444444444444444444444',
      feePayerMode: 'merchant_absorbs',
      webhookUrl: 'https://merchant.example/webhook',
      operatorFeeBps: 200,
      disabledAt: null,
    },
  ],
};

const OPERATOR_CONNECTION = {
  id: 'gmail-op',
  projectId: null,
  accountScope: 'operator',
  emailAddress: 'operator-alerts@example.test',
  status: 'connected',
  connected: true,
  allowlist: [{ sender: 'alerts@bank.example', dkimDomain: 'bank.example' }],
  tokenExpiresAt: 1767225600,
  lastPolledAt: '2026-12-31 09:55:00 UTC',
  lastError: null,
  createdAt: '2026-12-30 08:00:00 UTC',
};

const MERCHANT_CONNECTION = {
  id: 'gmail-merchant',
  projectId: 'p1',
  accountScope: 'merchant',
  emailAddress: 'merchant-alerts@example.test',
  status: 'connected',
  connected: true,
  allowlist: [],
  tokenExpiresAt: 1767225600,
  lastPolledAt: null,
  lastError: 'token refresh failed',
  createdAt: '2026-12-30 09:00:00 UTC',
};

const OUTBOX = {
  emails: [
    {
      id: 'mail-1',
      template: 'password_reset',
      recipient: 'merchant@example.test',
      status: 'pending',
      attempts: 2,
      lastError: 'provider_unreachable',
      createdAt: '2026-12-31 10:00:00 UTC',
      sentAt: null,
    },
    {
      id: 'mail-2',
      template: 'payment_received',
      recipient: 'operator@example.test',
      status: 'sent',
      attempts: 1,
      lastError: null,
      createdAt: '2026-12-31 09:00:00 UTC',
      sentAt: '2026-12-31 09:00:05 UTC',
    },
  ],
};

function mockGets() {
  get.mockImplementation((path: string) => {
    if (path === '/api/projects') return Promise.resolve(PROJECTS);
    if (path === '/api/fiat/gmail/connection') return Promise.resolve({ connection: OPERATOR_CONNECTION });
    if (path === '/api/fiat/gmail/connections')
      return Promise.resolve({ connections: [OPERATOR_CONNECTION, MERCHANT_CONNECTION] });
    if (path === '/api/projects/p1/fiat/gmail/connection')
      return Promise.resolve({ connection: MERCHANT_CONNECTION });
    if (path === '/api/email/outbox') return Promise.resolve(OUTBOX);
    return Promise.reject(new Error('unmocked GET ' + path));
  });
}

function renderPage() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={client}>
      <MemoryRouter>
        <ChannelsPage />
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

function panel(title: string): HTMLElement {
  const section = screen.getByText(title).closest('section');
  if (!section) throw new Error('no panel for ' + title);
  return section as HTMLElement;
}

beforeEach(() => {
  vi.clearAllMocks();
  mockGets();
  post.mockResolvedValue({});
  put.mockResolvedValue({ connection: OPERATOR_CONNECTION });
});

describe('Channels (story N7)', () => {
  it('shows the shared loading state while the section reads are in flight', () => {
    get.mockImplementation(() => new Promise(() => {}));
    renderPage();
    expect(screen.getAllByRole('status', { name: 'Loading' }).length).toBeGreaterThan(0);
    expect(screen.queryByText(/Mailbox:/)).toBeNull();
  });

  it('renders the served operator connection, its allowlist and the oversight list', async () => {
    renderPage();
    const operator = panel('Gmail — your mailbox');
    expect(await within(operator).findByText('Mailbox: operator-alerts@example.test')).toBeTruthy();
    expect(within(operator).getByText('Status: connected')).toBeTruthy();
    expect(within(operator).getByText('alerts@bank.example · bank.example')).toBeTruthy();
    // The oversight table renders both connections read-only.
    expect(within(operator).getByText('merchant-alerts@example.test')).toBeTruthy();
    expect(within(operator).getByText('merchant')).toBeTruthy();
  });

  it('renders the merchant connection in his own project scope when the project is picked', async () => {
    renderPage();
    const merchant = panel('Gmail — merchant mailbox');
    const picker = await within(merchant).findByLabelText('Merchant project');
    fireEvent.change(picker, { target: { value: 'p1' } });
    expect(await within(merchant).findByText('Mailbox: merchant-alerts@example.test')).toBeTruthy();
    expect(within(merchant).getByText('Last error: token refresh failed')).toBeTruthy();
    expect(
      within(merchant).getByText('No bank senders are on this connection’s allowlist yet.'),
    ).toBeTruthy();
  });

  it('renders the honest not-connected line when the node serves no connection', async () => {
    get.mockImplementation((path: string) => {
      if (path === '/api/fiat/gmail/connection') return Promise.reject(new Error('no gmail connection'));
      if (path === '/api/fiat/gmail/connections') return Promise.resolve({ connections: [] });
      if (path === '/api/projects') return Promise.resolve(PROJECTS);
      if (path === '/api/email/outbox') return Promise.resolve({ emails: [] });
      return Promise.reject(new Error('unmocked GET ' + path));
    });
    renderPage();
    const operator = panel('Gmail — your mailbox');
    expect(await within(operator).findByText('No Gmail mailbox is connected in this scope yet.')).toBeTruthy();
    expect(within(operator).getByText('Connect Gmail')).toBeTruthy();
    expect(within(operator).queryByText(/This could not be loaded/)).toBeNull();
  });

  it('renders the outbox rows as delivery state only, with no params anywhere', async () => {
    renderPage();
    const outbox = panel('Email outbox');
    expect(await within(outbox).findByText('merchant@example.test')).toBeTruthy();
    expect(within(outbox).getByText('password_reset')).toBeTruthy();
    expect(within(outbox).getByText('pending')).toBeTruthy();
    expect(within(outbox).getByText('2')).toBeTruthy();
    expect(within(outbox).getByText('Last error: provider_unreachable')).toBeTruthy();
    expect(within(outbox).getByText('operator@example.test')).toBeTruthy();
    expect(within(outbox).getByText('payment_received')).toBeTruthy();
    expect(within(outbox).getByText('Sent: 2026-12-31 09:00:05 UTC')).toBeTruthy();
    expect(document.body.textContent).not.toContain('reset-token');
  });
});
