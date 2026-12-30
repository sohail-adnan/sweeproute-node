import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { render, screen } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { beforeEach, describe, expect, it, vi, type Mock } from 'vitest';
import { api } from '../lib/api/client';
import { BackupPage } from './backup-page';

// The rendered behaviour is the retired pageBackup(): freshness in
// whole hours with its badge, the integrity line, the detail and
// the folder.
vi.mock('../lib/api/client', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../lib/api/client')>();
  return { ...actual, api: { get: vi.fn(), post: vi.fn(), put: vi.fn() } };
});

const get = api.get as unknown as Mock;

function renderBackup() {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={queryClient}>
      <MemoryRouter initialEntries={['/backup']}>
        <Routes>
          <Route path="/backup" element={<BackupPage />} />
        </Routes>
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

beforeEach(() => {
  vi.clearAllMocks();
  get.mockImplementation((path: string) => {
    if (path === '/api/backup/status') {
      return Promise.resolve({
        directory: '/var/backups/sweeproute',
        newestFile: 'node-2026-12-30.sql.gz',
        newestAgeSecs: 7200,
        maxAgeSecs: 86400,
        fresh: true,
        verified: true,
        detail: 'Backup verified against its checksum.',
      });
    }
    return Promise.reject(new Error('unexpected ' + path));
  });
});

describe('BackupPage', () => {
  it('renders the fresh, verified backup word for word', async () => {
    renderBackup();
    expect(await screen.findByText('Newest backup is 2 hour(s) old.')).toBeInTheDocument();
    expect(screen.getByText('The backup file passed its integrity check.')).toBeInTheDocument();
    expect(screen.getByText('Backup verified against its checksum.')).toBeInTheDocument();
    expect(screen.getByText('/var/backups/sweeproute')).toBeInTheDocument();
    expect(screen.getAllByText('Live').length).toBe(2);
  });

  it('renders the no-backup and unverified lines with their badges', async () => {
    get.mockImplementation((path: string) => {
      if (path === '/api/backup/status') {
        return Promise.resolve({
          directory: '',
          newestFile: null,
          newestAgeSecs: null,
          maxAgeSecs: 86400,
          fresh: false,
          verified: false,
          detail: '',
        });
      }
      return Promise.reject(new Error('unexpected ' + path));
    });
    renderBackup();
    expect(await screen.findByText('No backup file found yet.')).toBeInTheDocument();
    expect(screen.getByText('Failed')).toBeInTheDocument();
    expect(
      screen.getByText('The backup file has not passed its integrity check.'),
    ).toBeInTheDocument();
    expect(screen.getByText('Waiting')).toBeInTheDocument();
    expect(screen.getByText('No detail reported.')).toBeInTheDocument();
    expect(screen.getByText('Folder unavailable')).toBeInTheDocument();
  });
});
