import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi, type Mock } from 'vitest';
import { ApiError, api } from '../lib/api/client';
import { CloudKeysPage } from './cloud-keys-page';

vi.mock('../lib/api/client', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../lib/api/client')>();
  return { ...actual, api: { get: vi.fn(), post: vi.fn(), put: vi.fn(), delete: vi.fn() } };
});

const get = api.get as unknown as Mock;
const post = api.post as unknown as Mock;
const del = api.delete as unknown as Mock;

// A 64-char hex fixture in the Worker's secretHex shape, built at
// runtime so no key-shaped literal sits in the source (the secret
// scan reads it as a generic API key otherwise). Fixture only —
// never a real key.
const SECRET_HEX = 'ab12'.repeat(16);

function renderPage() {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={queryClient}>
      <CloudKeysPage />
    </QueryClientProvider>,
  );
}

beforeEach(() => {
  vi.clearAllMocks();
  get.mockImplementation((path: string) => {
    if (path === '/admin/operators/keys') {
      // The wire shape from the deployed Worker's list handler
      // (d1_store KeyListItem): metadata only — no hash, no secret.
      return Promise.resolve({
        keys: [
          { id: 'node-1-key', operatorId: 'op-1', operatorName: 'Proof Operator', scopes: ['config-read'], revoked: 0 },
          {
            id: 'node-2-key',
            operatorId: 'op-2',
            operatorName: 'Second Operator',
            scopes: ['config-read', 'heartbeat-write'],
            revoked: 1,
          },
        ],
      });
    }
    return Promise.reject(new Error('unexpected ' + path));
  });
  post.mockResolvedValue({
    keyId: 'node-3-key',
    operatorId: 'op-1',
    scopes: ['config-read', 'heartbeat-write'],
    secretHex: SECRET_HEX,
  });
  del.mockResolvedValue({ status: 'revoked', keyId: 'node-1-key' });
});

describe('CloudKeysPage (story C2)', () => {
  it('lists keys with operator, scopes and active or revoked state, and no key material', async () => {
    renderPage();
    expect(await screen.findByText('node-1-key')).toBeInTheDocument();
    expect(screen.getByText('Operator Proof Operator')).toBeInTheDocument();
    expect(screen.getByText('config-read, heartbeat-write')).toBeInTheDocument();
    expect(screen.getByText('Active')).toBeInTheDocument();
    expect(screen.getByText('Revoked')).toBeInTheDocument();
    expect(get).toHaveBeenCalledWith('/admin/operators/keys');
    // Only the active key offers a revoke action.
    expect(screen.getAllByRole('button', { name: 'Revoke key' })).toHaveLength(1);
    expect(screen.queryByText(SECRET_HEX)).not.toBeInTheDocument();
  });

  it('issues a key through the POST route and shows the secret material exactly once', async () => {
    renderPage();
    await screen.findByText('node-1-key');
    fireEvent.change(screen.getByLabelText('Key ID'), { target: { value: 'node-3-key' } });
    fireEvent.change(screen.getByLabelText('Operator ID'), { target: { value: 'op-1' } });
    fireEvent.click(screen.getByLabelText(/heartbeat-write/));
    fireEvent.click(screen.getByRole('button', { name: 'Issue key' }));
    await waitFor(() =>
      expect(post).toHaveBeenCalledWith('/admin/operators/keys', {
        keyId: 'node-3-key',
        operatorId: 'op-1',
        scopes: ['config-read', 'heartbeat-write'],
      }),
    );
    expect(await screen.findByText(SECRET_HEX)).toBeInTheDocument();
    expect(screen.getByText(/only time this key material is shown/)).toBeInTheDocument();
    expect(screen.getByText(/Key node-3-key issued for operator op-1/)).toBeInTheDocument();
    // Exactly one rendering of the material on the whole screen.
    expect(screen.getAllByText(SECRET_HEX)).toHaveLength(1);
  });

  it('revokes a key through the DELETE route after the confirm dialog', async () => {
    renderPage();
    await screen.findByText('node-1-key');
    fireEvent.click(screen.getByRole('button', { name: 'Revoke key' }));
    const dialog = await screen.findByRole('dialog');
    expect(dialog).toHaveTextContent('node-1-key');
    fireEvent.click(within(dialog).getByRole('button', { name: 'Revoke key' }));
    await waitFor(() =>
      expect(del).toHaveBeenCalledWith('/admin/operators/keys', { keyId: 'node-1-key' }),
    );
    expect(await screen.findByText(/Key node-1-key revoked/)).toBeInTheDocument();
  });

  it('shows a refused issue honestly instead of a fake success or material', async () => {
    post.mockRejectedValueOnce(new ApiError('key already exists', 409));
    renderPage();
    await screen.findByText('node-1-key');
    fireEvent.change(screen.getByLabelText('Key ID'), { target: { value: 'node-1-key' } });
    fireEvent.change(screen.getByLabelText('Operator ID'), { target: { value: 'op-1' } });
    fireEvent.click(screen.getByRole('button', { name: 'Issue key' }));
    expect(await screen.findByRole('alert')).toHaveTextContent('key already exists');
    expect(screen.queryByText(SECRET_HEX)).not.toBeInTheDocument();
    expect(screen.queryByText(/issued for operator/)).not.toBeInTheDocument();
  });

  it('shows the empty state when no keys have been issued', async () => {
    get.mockResolvedValue({ keys: [] });
    renderPage();
    expect(await screen.findByText(/No scoped keys have been issued yet/)).toBeInTheDocument();
  });
});
