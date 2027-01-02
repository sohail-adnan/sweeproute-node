import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi, type Mock } from 'vitest';
import { ApiError, api } from '../lib/api/client';
import { CloudIdentitiesPage } from './cloud-identities-page';

vi.mock('../lib/api/client', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../lib/api/client')>();
  return { ...actual, api: { get: vi.fn(), post: vi.fn(), put: vi.fn(), delete: vi.fn() } };
});

const get = api.get as unknown as Mock;
const post = api.post as unknown as Mock;
const del = api.delete as unknown as Mock;

// A 64-char hex fixture in the Worker's managed-token shape, built
// at runtime so no token-shaped literal sits in the source (the
// secret scan reads it as a generic API key otherwise). Fixture
// only — never a real token.
const TOKEN = 'ab12'.repeat(16);
const ROTATED_TOKEN = 'cd34'.repeat(16);

// Fixed clock readings for the wire rows: issued 2023-11-14, one
// identity expiring in 2100 (active), one already revoked.
const CREATED_AT = 1_700_000_000;
const FAR_FUTURE = 4_102_444_800;

function renderPage() {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={queryClient}>
      <CloudIdentitiesPage />
    </QueryClientProvider>,
  );
}

beforeEach(() => {
  vi.clearAllMocks();
  get.mockImplementation((path: string) => {
    if (path === '/admin/identities') {
      // The wire shape from the deployed Worker's list handler
      // (d1_store AdminIdentityListItem): metadata only — no hash,
      // no token.
      return Promise.resolve({
        identities: [
          {
            id: 'alice',
            createdBy: 'carol',
            createdAt: CREATED_AT,
            expiresAt: FAR_FUTURE,
            revokedAt: null,
          },
          {
            id: 'bob',
            createdBy: 'carol',
            createdAt: CREATED_AT,
            expiresAt: null,
            revokedAt: CREATED_AT + 60,
          },
        ],
      });
    }
    return Promise.reject(new Error('unexpected ' + path));
  });
  post.mockImplementation((path: string, body: { id: string }) => {
    if (path === '/admin/identities') {
      return Promise.resolve({ id: body.id, token: TOKEN, expiresAt: null });
    }
    if (path === '/admin/identities/rotate') {
      return Promise.resolve({ id: body.id, token: ROTATED_TOKEN });
    }
    return Promise.reject(new Error('unexpected ' + path));
  });
  del.mockResolvedValue({ status: 'revoked', id: 'alice' });
});

describe('CloudIdentitiesPage (C-AUTH Part 4)', () => {
  it('lists identities with issuer, state and no credential material', async () => {
    renderPage();
    expect(await screen.findByText('alice')).toBeInTheDocument();
    expect(screen.getByText('bob')).toBeInTheDocument();
    expect(screen.getAllByText('Issued by carol')).toHaveLength(2);
    expect(screen.getByText('Active')).toBeInTheDocument();
    expect(screen.getByText('Revoked')).toBeInTheDocument();
    expect(get).toHaveBeenCalledWith('/admin/identities');
    // Only the non-revoked identity offers actions.
    expect(screen.getAllByRole('button', { name: 'Rotate token' })).toHaveLength(1);
    expect(screen.getAllByRole('button', { name: 'Revoke identity' })).toHaveLength(1);
    expect(screen.queryByText(TOKEN)).not.toBeInTheDocument();
  });

  it('issues an identity through the POST route and shows the token exactly once', async () => {
    renderPage();
    await screen.findByText('alice');
    fireEvent.change(screen.getByLabelText('Identity ID'), { target: { value: 'dave' } });
    fireEvent.click(screen.getByRole('button', { name: 'Issue identity' }));
    await waitFor(() =>
      expect(post).toHaveBeenCalledWith('/admin/identities', { id: 'dave', expiresAt: null }),
    );
    expect(await screen.findByText(TOKEN)).toBeInTheDocument();
    expect(screen.getByText(/only time this token is shown/)).toBeInTheDocument();
    expect(screen.getByText(/Identity dave issued/)).toBeInTheDocument();
    // Exactly one rendering of the token on the whole screen.
    expect(screen.getAllByText(TOKEN)).toHaveLength(1);
  });

  it('sends an expiry when the issue form carries a lifetime in days', async () => {
    renderPage();
    await screen.findByText('alice');
    fireEvent.change(screen.getByLabelText('Identity ID'), { target: { value: 'dave' } });
    fireEvent.change(screen.getByLabelText(/Expires in days/), { target: { value: '30' } });
    fireEvent.click(screen.getByRole('button', { name: 'Issue identity' }));
    await waitFor(() => expect(post).toHaveBeenCalledWith('/admin/identities', expect.anything()));
    const body = post.mock.calls.find((c) => c[0] === '/admin/identities')?.[1] as {
      id: string;
      expiresAt: number | null;
    };
    expect(body.id).toBe('dave');
    expect(body.expiresAt).not.toBeNull();
    const expected = Math.floor(Date.now() / 1000) + 30 * 86_400;
    expect(Math.abs((body.expiresAt as number) - expected)).toBeLessThan(60);
  });

  it('rotates through the confirm dialog and shows the new token exactly once', async () => {
    renderPage();
    await screen.findByText('alice');
    fireEvent.click(screen.getByRole('button', { name: 'Rotate token' }));
    const dialog = await screen.findByRole('dialog');
    expect(dialog).toHaveTextContent('alice');
    fireEvent.click(within(dialog).getByRole('button', { name: 'Rotate token' }));
    await waitFor(() =>
      expect(post).toHaveBeenCalledWith('/admin/identities/rotate', { id: 'alice' }),
    );
    expect(await screen.findByText(ROTATED_TOKEN)).toBeInTheDocument();
    expect(screen.getAllByText(ROTATED_TOKEN)).toHaveLength(1);
    expect(screen.getByText(/old token stopped working at once/)).toBeInTheDocument();
  });

  it('revokes through the confirm dialog and the DELETE route', async () => {
    renderPage();
    await screen.findByText('alice');
    fireEvent.click(screen.getByRole('button', { name: 'Revoke identity' }));
    const dialog = await screen.findByRole('dialog');
    expect(dialog).toHaveTextContent('alice');
    fireEvent.click(within(dialog).getByRole('button', { name: 'Revoke identity' }));
    await waitFor(() => expect(del).toHaveBeenCalledWith('/admin/identities', { id: 'alice' }));
    expect(await screen.findByText(/Identity alice revoked/)).toBeInTheDocument();
  });

  it('renders the not-permitted note on a 403 write and shows no token', async () => {
    post.mockRejectedValue(new ApiError('admin role may not use this route', 403));
    renderPage();
    await screen.findByText('alice');
    fireEvent.change(screen.getByLabelText('Identity ID'), { target: { value: 'dave' } });
    fireEvent.click(screen.getByRole('button', { name: 'Issue identity' }));
    expect(await screen.findByText(/only a named admin identity can issue/)).toBeInTheDocument();
    expect(screen.queryByText(TOKEN)).not.toBeInTheDocument();
    expect(screen.queryByText(/Identity dave issued/)).not.toBeInTheDocument();
  });

  it('shows a refused issue honestly instead of a fake success or a token', async () => {
    post.mockRejectedValueOnce(new ApiError('admin identity already exists', 409));
    renderPage();
    await screen.findByText('alice');
    fireEvent.change(screen.getByLabelText('Identity ID'), { target: { value: 'alice' } });
    fireEvent.click(screen.getByRole('button', { name: 'Issue identity' }));
    expect(await screen.findByRole('alert')).toHaveTextContent('admin identity already exists');
    expect(screen.queryByText(TOKEN)).not.toBeInTheDocument();
  });

  it('shows the bootstrap empty state when no identities have been issued', async () => {
    get.mockResolvedValue({ identities: [] });
    renderPage();
    expect(await screen.findByText(/No managed admin identities yet/)).toBeInTheDocument();
  });
});
