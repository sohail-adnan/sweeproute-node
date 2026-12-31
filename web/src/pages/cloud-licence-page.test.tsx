import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi, type Mock } from 'vitest';
import { ApiError, api } from '../lib/api/client';
import { CloudLicencePage } from './cloud-licence-page';

vi.mock('../lib/api/client', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../lib/api/client')>();
  return { ...actual, api: { get: vi.fn(), post: vi.fn(), put: vi.fn(), delete: vi.fn() } };
});

const post = api.post as unknown as Mock;

function renderPage() {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={queryClient}>
      <CloudLicencePage />
    </QueryClientProvider>,
  );
}

beforeEach(() => {
  vi.clearAllMocks();
  post.mockResolvedValue({
    status: 'revoked',
    operatorId: 'op-1',
    revocationMode: 'immediate',
    revocationGraceDays: 0,
    revocationEffectiveAt: 1767000000,
    epoch: 5,
    scope: 'new_invoices_only',
  });
});

describe('CloudLicencePage (story C3)', () => {
  it('states plainly that there is no licence read route', () => {
    renderPage();
    expect(screen.getByText(/no licence read route in the cloud today/)).toBeInTheDocument();
  });

  it('revokes through POST /admin/licence/revoke only after the confirm dialog', async () => {
    renderPage();
    fireEvent.change(screen.getByLabelText('Operator ID'), { target: { value: 'op-1' } });
    fireEvent.click(screen.getByRole('button', { name: 'Revoke licence' }));
    expect(post).not.toHaveBeenCalled();
    const dialog = await screen.findByRole('dialog');
    expect(dialog).toHaveTextContent('Revoke this licence?');
    fireEvent.click(screen.getAllByRole('button', { name: 'Revoke licence' }).at(-1)!);
    await waitFor(() =>
      expect(post).toHaveBeenCalledWith('/admin/licence/revoke', {
        operatorId: 'op-1',
        revokedAt: expect.any(Number),
        revocationMode: 'immediate',
        revocationGraceDays: 0,
        confirm: true,
      }),
    );
    expect(await screen.findByText(/Licence revoked for operator op-1/)).toBeInTheDocument();
  });

  it('sends grace mode with its grace days', async () => {
    renderPage();
    fireEvent.change(screen.getByLabelText('Operator ID'), { target: { value: 'op-1' } });
    fireEvent.change(screen.getByLabelText('When the revocation takes effect'), {
      target: { value: 'grace' },
    });
    fireEvent.change(screen.getByLabelText('Grace period in days (1 to 90)'), {
      target: { value: '14' },
    });
    fireEvent.click(screen.getByRole('button', { name: 'Revoke licence' }));
    fireEvent.click(screen.getAllByRole('button', { name: 'Revoke licence' }).at(-1)!);
    await waitFor(() =>
      expect(post).toHaveBeenCalledWith('/admin/licence/revoke', {
        operatorId: 'op-1',
        revokedAt: expect.any(Number),
        revocationMode: 'grace',
        revocationGraceDays: 14,
        confirm: true,
      }),
    );
  });

  it('shows a refusal honestly instead of a fake success', async () => {
    post.mockRejectedValueOnce(new ApiError('licence not found', 404));
    renderPage();
    fireEvent.change(screen.getByLabelText('Operator ID'), { target: { value: 'op-9' } });
    fireEvent.click(screen.getByRole('button', { name: 'Revoke licence' }));
    fireEvent.click(screen.getAllByRole('button', { name: 'Revoke licence' }).at(-1)!);
    expect(await screen.findByRole('alert')).toHaveTextContent('licence not found');
    expect(screen.queryByText(/Licence revoked/)).not.toBeInTheDocument();
  });
});
