import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { fireEvent, render, screen } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { beforeEach, describe, expect, it, vi, type Mock } from 'vitest';
import { api } from '../lib/api/client';
import { SettingsPage } from './settings-page';

// The rendered behaviour is the retired pageSettings(): the tenant
// rows from the overview record, the fixed fee and environment
// lines, the theme row and the three shortcut buttons.
vi.mock('../lib/api/client', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../lib/api/client')>();
  return { ...actual, api: { get: vi.fn(), post: vi.fn(), put: vi.fn() } };
});

const get = api.get as unknown as Mock;
const put = api.put as unknown as Mock;

// The real GET /api/settings/config shape (story N9), trimmed to
// the rows these tests exercise: one writable value, one unset
// writable value, one secret-bearing key, one excluded group.
const CONFIG_FIXTURE = {
  configFile: '/srv/node/node.toml',
  entries: [
    {
      key: 'PORT',
      group: 'server',
      kind: 'integer',
      secret: false,
      isSet: true,
      value: '8080',
      source: 'default',
      pendingValue: null,
      pendingSet: null,
      appliesAt: 'restart',
      writable: true,
      writeBlockedReason: null,
    },
    {
      key: 'BACKUP_DIR',
      group: 'backup',
      kind: 'string',
      secret: false,
      isSet: false,
      value: null,
      source: 'default',
      pendingValue: null,
      pendingSet: null,
      appliesAt: 'restart',
      writable: true,
      writeBlockedReason: null,
    },
    {
      key: 'SENTRY_DSN',
      group: 'telemetry',
      kind: 'string',
      secret: true,
      isSet: true,
      value: null,
      source: 'environment',
      pendingValue: null,
      pendingSet: false,
      appliesAt: 'restart',
      writable: false,
      writeBlockedReason:
        'Secret-bearing keys are never written through this surface; set them through the secret manager or the deployment environment.',
    },
  ],
  excludedGroups: [
    {
      id: 'module-switches',
      label: 'Module enable and disable switches',
      keys: ['SWEEPROUTE_ENABLED_MODULES', 'SWEEPROUTE_DISABLED_MODULES'],
      reason:
        "Awaiting the owner's decision on the proposed screens (control map: proposed extensions of story N9).",
    },
  ],
};

function renderSettings() {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={queryClient}>
      <MemoryRouter initialEntries={['/settings']}>
        <Routes>
          <Route path="/settings" element={<SettingsPage />} />
          <Route path="/cloud" element={<div>Cloud link page</div>} />
          <Route path="/backup" element={<div>Backup page</div>} />
          <Route path="/security" element={<div>Security page</div>} />
        </Routes>
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

beforeEach(() => {
  vi.clearAllMocks();
  get.mockImplementation((path: string) => {
    if (path === '/api/overview') {
      return Promise.resolve({
        user: { email: 'operator@sweeproute.test', role: 'operator_admin' },
        tenant: {
          name: 'Acme Payments',
          mode: 'hybrid',
          operatorCollector: '0x1111111111111111111111111111111111111111',
        },
      });
    }
    if (path === '/api/settings/config') return Promise.resolve(CONFIG_FIXTURE);
    return Promise.reject(new Error('unexpected ' + path));
  });
});

describe('SettingsPage', () => {
  it('renders the tenant rows and the fixed lines word for word', async () => {
    renderSettings();
    expect(await screen.findByText('Acme Payments')).toBeInTheDocument();
    expect(screen.getByText('hybrid')).toBeInTheDocument();
    expect(screen.getByText('0x1111111111111111111111111111111111111111')).toBeInTheDocument();
    expect(screen.getByText('USD 1.00 plus 1% on each payment')).toBeInTheDocument();
    expect(screen.getByText('Testnet. No real money moves on this dashboard.')).toBeInTheDocument();
    expect(screen.getByText('Waiting')).toBeInTheDocument();
    expect(
      screen.getByText('Light and dark are both supported. Your choice is remembered on this device.'),
    ).toBeInTheDocument();
  });

  it('shows the unset lines when the tenant record is empty', async () => {
    get.mockImplementation((path: string) => {
      if (path === '/api/settings/config') return Promise.resolve(CONFIG_FIXTURE);
      if (path === '/api/overview') return Promise.resolve({ user: null, tenant: {} });
      return Promise.reject(new Error('unexpected ' + path));
    });
    renderSettings();
    expect(await screen.findByText('Name unavailable')).toBeInTheDocument();
    expect(screen.getByText('Mode unavailable')).toBeInTheDocument();
    expect(
      screen.getByText('Not set. Set it during first setup, or ask for help to change it.'),
    ).toBeInTheDocument();
  });

  it('renders the central configuration with sources, masked secrets and exclusions', async () => {
    renderSettings();
    expect(await screen.findByText('Central configuration')).toBeInTheDocument();
    expect(await screen.findByText('PORT')).toBeInTheDocument();
    expect(screen.getByText('8080')).toBeInTheDocument();
    expect(screen.getByText('/srv/node/node.toml')).toBeInTheDocument();
    // The secret-bearing key shows set state and the never-shown
    // note, and offers no edit control.
    expect(screen.getByText('SENTRY_DSN')).toBeInTheDocument();
    expect(
      screen.getByText(/Secret-bearing\. The value is never shown here\./),
    ).toBeInTheDocument();
    // The excluded group is named with its keys and reason.
    expect(screen.getByText('Module enable and disable switches')).toBeInTheDocument();
    expect(screen.getByText(/SWEEPROUTE_ENABLED_MODULES/)).toBeInTheDocument();
  });

  it('saves an edited value through the config API only', async () => {
    put.mockResolvedValue({ ...CONFIG_FIXTURE.entries[1], value: '/srv/backups', isSet: true });
    renderSettings();
    expect(await screen.findByText('BACKUP_DIR')).toBeInTheDocument();
    const editButtons = screen.getAllByRole('button', { name: 'Edit' });
    fireEvent.click(editButtons[1]);
    fireEvent.change(screen.getByLabelText('New value: BACKUP_DIR'), {
      target: { value: '/srv/backups' },
    });
    fireEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(
      await screen.findByText('Saved. It takes effect when the node restarts.'),
    ).toBeInTheDocument();
    expect(put).toHaveBeenCalledWith('/api/settings/config/BACKUP_DIR', {
      value: '/srv/backups',
    });
  });

  it('flips the theme through the shared switch and navigates the shortcuts', async () => {
    renderSettings();
    fireEvent.click(await screen.findByRole('button', { name: 'Switch light or dark theme' }));
    expect(document.documentElement.dataset.theme).toBe('dark');
    expect(document.cookie).toContain('sr-theme=dark');
    fireEvent.click(screen.getByRole('button', { name: 'Cloud link' }));
    expect(await screen.findByText('Cloud link page')).toBeInTheDocument();
  });
});
