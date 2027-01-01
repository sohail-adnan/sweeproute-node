import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { render, screen, waitFor, within } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { beforeEach, describe, expect, it, vi, type Mock } from 'vitest';
import { ALL_PAGES, pageById } from '../../config/nav';
import { api } from '../../lib/api/client';
import { NavLinks } from './nav-links';

vi.mock('../../lib/api/client', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../../lib/api/client')>();
  return { ...actual, api: { get: vi.fn(), post: vi.fn() } };
});

const get = api.get as unknown as Mock;

function renderNav(initialPath = '/') {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={queryClient}>
      <MemoryRouter initialEntries={[initialPath]}>
        <NavLinks />
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

beforeEach(() => {
  vi.clearAllMocks();
});

describe('NavLinks permission-aware visibility (MT-3)', () => {
  it('records Casbin permissions on registry entries and D6 reason on merchant-view', () => {
    const secrets = pageById('secret-manager');
    expect(secrets.permission).toEqual({ resource: 'secret_rotation', action: 'read' });
    const permissions = pageById('permissions');
    expect(permissions.permission).toEqual({ resource: 'policy', action: 'read' });
    const settings = pageById('settings');
    expect(settings.permission).toEqual({ resource: 'remote_patch', action: 'read' });
    const sweeps = pageById('sweeps');
    expect(sweeps.permission).toEqual({ resource: 'sweep', action: 'read' });

    const merchantView = pageById('merchant-view');
    expect(merchantView.status).toBe('planned');
    expect(merchantView.plannedReason).toMatch(/D6|common screens/i);

    // Every active page (except the planned placeholder) declares its Casbin permission.
    for (const p of ALL_PAGES) {
      if (p.status === 'planned') continue;
      expect(p.permission, p.id).toBeDefined();
    }
  });

  it('shows operator-only entries for an operator session', async () => {
    get.mockResolvedValue({
      role: 'root',
      permissions: [
        { resource: 'dashboard', action: 'read' },
        { resource: 'collector', action: 'read' },
        { resource: 'merchant', action: 'create' },
        { resource: 'project', action: 'read' },
        { resource: 'invoice', action: 'read' },
        { resource: 'wallet', action: 'read' },
        { resource: 'sweep', action: 'read' },
        { resource: 'policy', action: 'read' },
        { resource: 'secret_rotation', action: 'read' },
        { resource: 'remote_patch', action: 'read' },
      ],
    });
    renderNav();
    expect(await screen.findByRole('link', { name: 'Secrets' })).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Permissions' })).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Settings' })).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Sweeps' })).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Sweep settings' })).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Add merchant' })).toBeInTheDocument();
    expect(screen.getAllByRole('link', { name: 'Overview' })).toHaveLength(1);
    expect(screen.getByRole('link', { name: 'All projects' })).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Invoices' })).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Wallet balance' })).toBeInTheDocument();
    expect(screen.getByText('Merchant view (planned)')).toBeInTheDocument();
  });

  it('hides operator-only entries for a merchant session while keeping common entries', async () => {
    get.mockResolvedValue({
      role: 'merchant_admin',
      permissions: [
        { resource: 'dashboard', action: 'read' },
        { resource: 'project', action: 'read' },
        { resource: 'project', action: 'create' },
        { resource: 'invoice', action: 'read' },
        { resource: 'invoice', action: 'create' },
        { resource: 'wallet', action: 'read' },
        { resource: 'payout', action: 'read' },
        { resource: 'fiat', action: 'read' },
        { resource: 'api_key', action: 'read' },
      ],
    });
    renderNav();
    expect(await screen.findAllByRole('link', { name: 'Overview' })).toHaveLength(1);
    expect(screen.getByRole('link', { name: 'All projects' })).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Invoices' })).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Wallet balance' })).toBeInTheDocument();

    await waitFor(() => {
      expect(screen.queryByRole('link', { name: 'Secrets' })).not.toBeInTheDocument();
    });
    expect(screen.queryByRole('link', { name: 'Permissions' })).not.toBeInTheDocument();
    expect(screen.queryByRole('link', { name: 'Settings' })).not.toBeInTheDocument();
    expect(screen.queryByRole('link', { name: 'Sweeps' })).not.toBeInTheDocument();
    expect(screen.queryByRole('link', { name: 'Sweep settings' })).not.toBeInTheDocument();
    expect(screen.queryByRole('link', { name: 'Add merchant' })).not.toBeInTheDocument();
    expect(screen.queryByRole('link', { name: 'All merchants' })).not.toBeInTheDocument();
    expect(screen.queryByRole('link', { name: 'Health' })).not.toBeInTheDocument();
    expect(screen.queryByRole('link', { name: 'Alerts' })).not.toBeInTheDocument();
    expect(screen.queryByRole('link', { name: 'Backup' })).not.toBeInTheDocument();
    expect(screen.queryByRole('link', { name: 'Cloud link' })).not.toBeInTheDocument();
  });

  it('renders exactly one Overview link while other sections keep section link and home row', async () => {
    get.mockResolvedValue({
      role: 'root',
      permissions: [
        { resource: 'dashboard', action: 'read' },
        { resource: 'merchant', action: 'create' },
        { resource: 'invoice', action: 'read' },
      ],
    });
    renderNav();
    // The Overview section label and its home page share label and
    // target, so the rail carries a single link for that page.
    const overviewLinks = await screen.findAllByRole('link', { name: 'Overview' });
    expect(overviewLinks).toHaveLength(1);
    expect(overviewLinks[0]).toHaveAttribute('href', '/');
    // Sections whose home label differs from the section label keep
    // both the section link and the home page's own row.
    expect(screen.getByRole('link', { name: 'Merchants' })).toHaveAttribute('href', '/merchants');
    expect(screen.getByRole('link', { name: 'All merchants' })).toHaveAttribute('href', '/merchants');
    expect(screen.getByRole('link', { name: 'Money' })).toHaveAttribute('href', '/invoices');
    expect(screen.getByRole('link', { name: 'Invoices' })).toHaveAttribute('href', '/invoices');
  });

  it('marks the active section when a non-home page is open', async () => {
    get.mockResolvedValue({
      role: 'root',
      permissions: [
        { resource: 'invoice', action: 'read' },
        { resource: 'dashboard', action: 'read' },
      ],
    });
    const { container } = renderNav('/wallet-balance');
    const sectionHome = await within(container).findByRole('link', { name: 'Money' });
    expect(sectionHome).toHaveAttribute('href', '/invoices');
    expect(sectionHome).toHaveClass('bg-pill');
    expect(sectionHome).toHaveClass('border-accent');
  });
});
