import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { beforeEach, describe, expect, it, vi, type Mock } from 'vitest';
import { api } from '../lib/api/client';
import { PermissionsPage } from './permissions-page';

vi.mock('../lib/api/client', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../lib/api/client')>();
  return {
    ...actual,
    api: {
      get: vi.fn(),
      post: vi.fn(),
      put: vi.fn(),
      delete: vi.fn(),
    },
  };
});

const get = api.get as unknown as Mock;
const post = api.post as unknown as Mock;
const put = api.put as unknown as Mock;
const del = api.delete as unknown as Mock;

function renderPermissions() {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={queryClient}>
      <MemoryRouter initialEntries={['/permissions']}>
        <Routes>
          <Route path="/permissions" element={<PermissionsPage />} />
        </Routes>
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

const fullPerms = [
  { resource: 'policy', action: 'read' },
  { resource: 'policy', action: 'update' },
  { resource: 'user', action: 'read' },
  { resource: 'user', action: 'update' },
];

beforeEach(() => {
  vi.clearAllMocks();
  get.mockImplementation((path: string) => {
    if (path === '/api/rbac/me') {
      return Promise.resolve({ role: 'root', permissions: fullPerms });
    }
    if (path === '/api/rbac/roles') {
      return Promise.resolve({
        roles: [
          {
            id: 'root',
            label: 'Root',
            scope: 'tenant',
            description: 'Full tenant control.',
            grantedCount: 176,
          },
          {
            id: 'operator_admin',
            label: 'Operator admin',
            scope: 'tenant',
            description: 'Day-to-day node operations.',
            grantedCount: 175,
          },
        ],
      });
    }
    if (path.startsWith('/api/rbac/roles/')) {
      return Promise.resolve({
        role: {
          id: 'operator_admin',
          label: 'Operator admin',
          scope: 'tenant',
          description: 'Day-to-day node operations.',
        },
        granted: [{ resource: 'sweep', action: 'read' }],
        available: [{ resource: 'sweep', action: 'update' }],
      });
    }
    if (path === '/api/rbac/policies') {
      return Promise.resolve({
        policies: [
          {
            scope: 'tenant',
            role: 'operator_admin',
            domain: 'tenant:t1',
            resource: 'sweep',
            action: 'read',
          },
        ],
      });
    }
    if (path === '/api/rbac/assignments') {
      return Promise.resolve({
        users: [
          { id: 'u1', email: 'root@sweeproute.test', role: 'root', totpEnabled: false },
          { id: 'u2', email: 'op@sweeproute.test', role: 'operator_admin', totpEnabled: false },
        ],
        memberships: [
          {
            userId: 'u2',
            projectId: 'p1',
            projectName: 'Acme Store',
            role: 'merchant_admin',
          },
        ],
        projects: [{ id: 'p1', name: 'Acme Store' }],
      });
    }
    if (path === '/api/rbac/audit') {
      return Promise.resolve({
        events: [
          {
            id: 'a1',
            userId: 'u1',
            action: 'rbac.permission.revoked',
            details: { role: 'operator_admin', resource: 'sweep', action: 'read' },
            createdAt: '2026-12-31T00:00:00Z',
          },
        ],
      });
    }
    return Promise.reject(new Error('unexpected ' + path));
  });
  post.mockResolvedValue({ granted: true, changed: true });
  put.mockResolvedValue({ updated: true, saved: true });
  del.mockResolvedValue({ revoked: true, changed: true });
});

describe('PermissionsPage', () => {
  it('renders roles, permissions, assignments, enforced policies, and audit log', async () => {
    renderPermissions();
    expect(await screen.findByText('Role permissions: Operator admin')).toBeInTheDocument();
    expect((await screen.findAllByText('sweep:read')).length).toBeGreaterThan(0);
    expect(await screen.findByText('sweep:update')).toBeInTheDocument();
    expect(await screen.findByText('tenant:t1')).toBeInTheDocument();
    expect(await screen.findByText('rbac.permission.revoked')).toBeInTheDocument();
    expect(await screen.findByText('Acme Store — Merchant admin')).toBeInTheDocument();
  });

  it('calls Casbin revoke and grant endpoints on button clicks', async () => {
    renderPermissions();
    const removeBtns = await screen.findAllByRole('button', { name: 'Remove' });
    fireEvent.click(removeBtns[0]);
    await waitFor(() =>
      expect(del).toHaveBeenCalledWith(
        '/api/rbac/roles/operator_admin/permissions?resource=sweep&action=read',
      ),
    );

    const grantBtn = screen.getByRole('button', { name: 'Grant' });
    fireEvent.click(grantBtn);
    await waitFor(() =>
      expect(post).toHaveBeenCalledWith('/api/rbac/roles/operator_admin/permissions', {
        resource: 'sweep',
        action: 'update',
      }),
    );
  });

  it('hides policy mutation controls when Casbin does not grant policy:update', async () => {
    get.mockImplementation((path: string) => {
      if (path === '/api/rbac/me') {
        return Promise.resolve({
          role: 'viewer',
          permissions: [{ resource: 'policy', action: 'read' }],
        });
      }
      if (path === '/api/rbac/roles') return Promise.resolve({ roles: [] });
      if (path.startsWith('/api/rbac/roles/')) {
        return Promise.resolve({
          role: { id: 'operator_admin', label: 'Operator admin', scope: 'tenant', description: '' },
          granted: [{ resource: 'sweep', action: 'read' }],
          available: [{ resource: 'sweep', action: 'update' }],
        });
      }
      if (path === '/api/rbac/policies') return Promise.resolve({ policies: [] });
      if (path === '/api/rbac/audit') return Promise.resolve({ events: [] });
      return Promise.reject(new Error('unexpected ' + path));
    });

    renderPermissions();
    expect(await screen.findByText('sweep:read')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Remove' })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Grant' })).not.toBeInTheDocument();
    expect(
      screen.getByText('Permission user:read is required to view user role assignments.'),
    ).toBeInTheDocument();
  });

  it('denies access when Casbin does not grant policy:read', async () => {
    get.mockImplementation((path: string) => {
      if (path === '/api/rbac/me') {
        return Promise.resolve({ role: 'viewer', permissions: [] });
      }
      return Promise.reject(new Error('unexpected ' + path));
    });
    renderPermissions();
    expect(
      await screen.findByText('Your current Casbin permissions do not allow reading RBAC policies.'),
    ).toBeInTheDocument();
  });
});
