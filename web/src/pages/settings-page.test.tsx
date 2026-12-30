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

  it('flips the theme through the shared switch and navigates the shortcuts', async () => {
    renderSettings();
    fireEvent.click(await screen.findByRole('button', { name: 'Switch light or dark theme' }));
    expect(document.documentElement.dataset.theme).toBe('dark');
    expect(document.cookie).toContain('sr-theme=dark');
    fireEvent.click(screen.getByRole('button', { name: 'Cloud link' }));
    expect(await screen.findByText('Cloud link page')).toBeInTheDocument();
  });
});
