import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi, type Mock } from 'vitest';
import { ApiError, api } from '../lib/api/client';
import { CloudSignedConfigPage } from './cloud-signed-config-page';

vi.mock('../lib/api/client', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../lib/api/client')>();
  return { ...actual, api: { get: vi.fn(), post: vi.fn(), put: vi.fn(), delete: vi.fn() } };
});

const post = api.post as unknown as Mock;

const DOC = {
  keyId: 'platform-1',
  operatorId: 'op-1',
  epoch: 4,
  issuedAt: 1767000000,
  expiresAt: 1769600000,
  graceSecs: 0,
  revokedAt: 0,
  revocationMode: 'none',
  revocationGraceDays: 0,
  revocationReasonCode: 0,
  revocationEffectiveAt: 0,
  revocationRequestedBy: '',
  revocationSecondApprover: '',
  feePolicy: {
    defaultTerms: { flatMicros: 1000000, platformBps: 100 },
    tiers: [],
    operatorMarkupBps: 0,
    operatorBpsCap: 1500,
  },
  flags: 0,
  regionSwitches: [{ region: 'upi', enabled: true }],
  signatureHex: 'ab12',
};

function renderPage() {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={queryClient}>
      <CloudSignedConfigPage />
    </QueryClientProvider>,
  );
}

beforeEach(() => {
  vi.clearAllMocks();
  post.mockResolvedValue({ status: 'published', operatorId: 'op-1', epoch: 4 });
});

describe('CloudSignedConfigPage (story C3)', () => {
  it('states plainly that no admin read route exists for the current config', () => {
    renderPage();
    expect(screen.getByText(/no admin read route for the current published config/)).toBeInTheDocument();
  });

  it('publishes the pasted document through POST /admin/signed-config exactly as given', async () => {
    renderPage();
    fireEvent.change(screen.getByLabelText('Signed config document (JSON)'), {
      target: { value: JSON.stringify(DOC) },
    });
    fireEvent.click(screen.getByRole('button', { name: 'Publish signed config' }));
    await waitFor(() => expect(post).toHaveBeenCalledWith('/admin/signed-config', DOC));
    expect(await screen.findByText('Config published for operator op-1, epoch 4.')).toBeInTheDocument();
  });

  it('refuses a non-JSON paste before any call is made', async () => {
    renderPage();
    fireEvent.change(screen.getByLabelText('Signed config document (JSON)'), {
      target: { value: 'not json' },
    });
    fireEvent.click(screen.getByRole('button', { name: 'Publish signed config' }));
    expect(await screen.findByRole('alert')).toHaveTextContent('not a JSON document');
    expect(post).not.toHaveBeenCalled();
  });

  it('shows the publish lock refusal (409) honestly, never as a success', async () => {
    post.mockRejectedValueOnce(
      new ApiError(
        'region switch mismatch: config region switches do not match the stored region switches for this operator',
        409,
      ),
    );
    renderPage();
    fireEvent.change(screen.getByLabelText('Signed config document (JSON)'), {
      target: { value: JSON.stringify(DOC) },
    });
    fireEvent.click(screen.getByRole('button', { name: 'Publish signed config' }));
    expect(await screen.findByRole('alert')).toHaveTextContent('region switch mismatch');
    expect(screen.queryByText(/Config published/)).not.toBeInTheDocument();
  });
});
