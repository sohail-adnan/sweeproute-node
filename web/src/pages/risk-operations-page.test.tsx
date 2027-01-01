import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { fireEvent, render, screen, within } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { beforeEach, describe, expect, it, vi, type Mock } from 'vitest';
import { api } from '../lib/api/client';
import { RiskOperationsPage } from './risk-operations-page';

// Risk and operations (story N8): the screen binds the
// blacklist monitor routes, the analytics funnel, the live
// events socket and the Safe proposal. The operator off-ramp
// routes stay with Conversions, unified checkout creation stays
// with Fiat rails. The pinned
// behaviours: the served blacklist states and pauses render
// with the pause action posting the real body shape; the
// funnel renders the node's own counts and rates; the live
// feed opens the socket and renders a served event, and the
// proposal action posts its real shape and renders its answer.
vi.mock('../lib/api/client', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../lib/api/client')>();
  return { ...actual, api: { get: vi.fn(), post: vi.fn(), put: vi.fn() } };
});

const get = api.get as unknown as Mock;
const post = api.post as unknown as Mock;

const OPERATOR_PERMISSIONS = [
  { resource: 'blacklist', action: 'read' },
  { resource: 'blacklist', action: 'update' },
  { resource: 'collector', action: 'read' },
  { resource: 'fiat', action: 'read' },
  { resource: 'fiat', action: 'update' },
  { resource: 'project', action: 'read' },
  { resource: 'project', action: 'create' },
];

let grantedPermissions = OPERATOR_PERMISSIONS;

const BLACKLIST = {
  states: [
    {
      chainId: 84532,
      tokenAddress: '0x036cbd53842c5426634e7929541ec2318f3dcf7e',
      address: '0x9999999999999999999999999999999999999999',
      targetKind: 'platform',
      tenantId: null,
      projectId: null,
      blacklisted: true,
      firstDetectedBlock: 100,
      firstDetectedTx: '0xabc',
      lastCheckedBlock: 120,
    },
  ],
  pauses: [
    { chainId: 84532, scopeKind: 'platform', scopeId: '00000000-0000-0000-0000-000000000000', source: 'operator', reason: 'manual review' },
  ],
};

const FUNNEL = {
  funnel: [
    {
      projectId: 'p1',
      projectName: 'Acme Store',
      chainId: 84532,
      tokenAddress: '0x036cbd53842c5426634e7929541ec2318f3dcf7e',
      tokenSymbol: 'USDC',
      funnel: {
        totalCreated: 10,
        totalPaid: 8,
        totalSwept: 7,
        createdToPaidRate: 0.8,
        paidToSweptRate: 0.875,
        overallConversionRate: 0.7,
        periodStart: '2026-12-02T00:00:00Z',
        periodEnd: '2027-01-01T00:00:00Z',
      },
    },
  ],
  periodStart: '2026-12-02T00:00:00Z',
  periodEnd: '2027-01-01T00:00:00Z',
  days: 30,
};

class FakeWebSocket {
  static instances: FakeWebSocket[] = [];
  onopen: (() => void) | null = null;
  onmessage: ((event: { data: string }) => void) | null = null;
  onclose: (() => void) | null = null;
  onerror: (() => void) | null = null;
  sent: string[] = [];
  constructor(public url: string) {
    FakeWebSocket.instances.push(this);
  }
  send(data: string) {
    this.sent.push(data);
  }
  close() {}
}

function mockGets() {
  get.mockImplementation((path: string) => {
    if (path === '/api/rbac/me') return Promise.resolve({ role: 'operator_admin', permissions: grantedPermissions });
    if (path === '/api/blacklist/status') return Promise.resolve(BLACKLIST);
    if (path.startsWith('/api/analytics/funnel')) return Promise.resolve(FUNNEL);
    return Promise.reject(new Error('unmocked GET ' + path));
  });
}

function renderPage() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={client}>
      <MemoryRouter>
        <RiskOperationsPage />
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
  grantedPermissions = OPERATOR_PERMISSIONS;
  FakeWebSocket.instances = [];
  vi.stubGlobal('WebSocket', FakeWebSocket);
  mockGets();
  post.mockImplementation((path: string) => {
    if (path === '/api/blacklist/pause')
      return Promise.resolve({ chainId: 84532, scopeKind: 'platform', scopeId: '00000000-0000-0000-0000-000000000000', paused: true });
    if (path === '/api/blacklist/resume')
      return Promise.resolve({ chainId: 84532, scopeKind: 'platform', scopeId: '00000000-0000-0000-0000-000000000000', paused: false, lifted: 1 });
    if (path === '/api/platform-collector/safe-proposal')
      return Promise.resolve({ chainId: 84532, safe: '0x1111111111111111111111111111111111111111', proposal: { version: '1.0' } });
    return Promise.reject(new Error('unmocked POST ' + path));
  });
});

describe('Risk and operations (story N8)', () => {
  it('renders the served blacklist states and pauses and posts a pause in the real shape', async () => {
    renderPage();
    const section = panel('Blacklist monitor');
    expect(await within(section).findByText('0x9999999999999999999999999999999999999999')).toBeTruthy();
    expect(within(section).getByText('Blacklisted')).toBeTruthy();
    expect(within(section).getByText(/manual review/)).toBeTruthy();
    fireEvent.change(within(section).getByLabelText('Chain identifier'), { target: { value: '84532' } });
    fireEvent.click(within(section).getByRole('button', { name: 'Pause new invoices' }));
    expect(await within(section).findByText(/Paused: chain 84532, scope platform/)).toBeTruthy();
    expect(post).toHaveBeenCalledWith('/api/blacklist/pause', { chainId: 84532, scopeKind: 'platform' });
  });

  it('posts resume only when the served Casbin state grants blacklist update', async () => {
    renderPage();
    const section = panel('Blacklist monitor');
    await within(section).findByText('Blacklisted');
    fireEvent.change(within(section).getByLabelText('Chain identifier'), { target: { value: '84532' } });
    fireEvent.click(within(section).getByRole('button', { name: 'Resume new invoices' }));
    expect(await within(section).findByText(/Pauses lifted: 1/)).toBeTruthy();
    expect(post).toHaveBeenCalledWith('/api/blacklist/resume', { chainId: 84532, scopeKind: 'platform' });
  });

  it('keeps blacklist status readable but hides actions without served update permission', async () => {
    grantedPermissions = [{ resource: 'blacklist', action: 'read' }];
    renderPage();
    const section = panel('Blacklist monitor');
    expect(await within(section).findByText('Blacklisted')).toBeTruthy();
    expect(within(section).queryByRole('button', { name: 'Pause new invoices' })).toBeNull();
    expect(within(section).getByText(/do not allow pausing or resuming/)).toBeTruthy();
  });

  it('renders the funnel counts and rates exactly as served', async () => {
    renderPage();
    const section = panel('Analytics funnel');
    expect(await within(section).findByText(/Created: 10 · Paid: 8 · Swept: 7/)).toBeTruthy();
    expect(within(section).getByText(/Created to paid: 0.8/)).toBeTruthy();
  });

  it('opens the live events socket and renders a served event', async () => {
    renderPage();
    const section = panel('Live events');
    const socket = FakeWebSocket.instances[0];
    expect(socket.url).toContain('/api/events/ws');
    socket.onopen?.();
    expect(await within(section).findByText('Feed: open')).toBeTruthy();
    expect(socket.sent[0]).toContain('"ping"');
    socket.onmessage?.({ data: '{"type":"event","topic":"invoice","payload":"paid"}' });
    expect(await within(section).findByText(/invoice/)).toBeTruthy();
  });

  it('builds a Safe proposal in the real request shape', async () => {
    renderPage();
    const collector = panel('Platform collector Safe proposal');
    fireEvent.change(await within(collector).findByLabelText('Chain identifier'), { target: { value: '84532' } });
    fireEvent.click(within(collector).getByRole('button', { name: 'Build Safe proposal' }));
    expect(await within(collector).findByText(/Safe: 0x1111/)).toBeTruthy();
    expect(post).toHaveBeenCalledWith('/api/platform-collector/safe-proposal', { chainId: 84532 });
  });
});
