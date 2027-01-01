import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi, type Mock } from 'vitest';
import { ApiError, api } from '../lib/api/client';
import { CloudPoliciesPage } from './cloud-policies-page';

vi.mock('../lib/api/client', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../lib/api/client')>();
  return { ...actual, api: { get: vi.fn(), post: vi.fn(), put: vi.fn(), delete: vi.fn() } };
});

const get = api.get as unknown as Mock;
const put = api.put as unknown as Mock;

const POLICY = {
  chainId: 84532,
  operatorCollector: '0x1234567890abcdef1234567890abcdef12345678',
  recipient: '0x234567890abcdef1234567890abcdef123456789',
  flatFeeUsdMicros: 12345678,
  platformFeeBps: 321,
  operatorFeeBps: 654,
  epoch: 8,
};

function renderPage() {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={queryClient}>
      <CloudPoliciesPage />
    </QueryClientProvider>,
  );
}

async function lookupPolicy() {
  fireEvent.change(screen.getByLabelText('Chain ID'), { target: { value: '84532' } });
  fireEvent.change(screen.getByLabelText('Operator collector'), {
    target: { value: POLICY.operatorCollector },
  });
  fireEvent.click(screen.getByRole('button', { name: 'Load policy' }));
}

beforeEach(() => {
  vi.clearAllMocks();
  get.mockResolvedValue({ policy: POLICY });
  put.mockResolvedValue({ status: 'updated', policy: { ...POLICY, epoch: 9 } });
});

describe('CloudPoliciesPage (story C4)', () => {
  it('looks up and renders the complete server-served policy, including raw micros', async () => {
    renderPage();
    await lookupPolicy();

    expect(await screen.findByText(String(POLICY.flatFeeUsdMicros))).toBeInTheDocument();
    expect(screen.getByText(String(POLICY.chainId))).toBeInTheDocument();
    expect(screen.getByText(POLICY.operatorCollector)).toBeInTheDocument();
    expect(screen.getByText(POLICY.recipient)).toBeInTheDocument();
    expect(screen.getByText(String(POLICY.platformFeeBps))).toBeInTheDocument();
    expect(screen.getByText(String(POLICY.operatorFeeBps))).toBeInTheDocument();
    expect(screen.getByText(String(POLICY.epoch)).closest('div')).toBeInTheDocument();
    expect(get).toHaveBeenCalledWith(
      '/admin/policies?chainId=84532&operatorCollector=' + encodeURIComponent(POLICY.operatorCollector),
    );
  });

  it('hands off from the policy skeleton to the server response', async () => {
    let resolveRead!: (value: { policy: typeof POLICY }) => void;
    get.mockReturnValueOnce(
      new Promise<{ policy: typeof POLICY }>((resolve) => {
        resolveRead = resolve;
      }),
    );
    const { container } = renderPage();
    await lookupPolicy();
    expect(screen.getByRole('status', { name: 'Loading fee policy…' })).toHaveAttribute('aria-busy', 'true');
    resolveRead({ policy: POLICY });
    expect(await screen.findByText(String(POLICY.flatFeeUsdMicros))).toBeInTheDocument();
    expect(container.querySelector('.skeleton-crossfade')).toBeInTheDocument();
  });

  it('sends the exact wrapper and renders the policy returned by the cloud', async () => {
    renderPage();
    await lookupPolicy();
    await screen.findByDisplayValue(String(POLICY.flatFeeUsdMicros));
    fireEvent.change(screen.getByLabelText('Flat fee (USD micros)'), { target: { value: '12345679' } });
    fireEvent.change(screen.getByLabelText('Previous-day settled volume (USD micros, optional)'), {
      target: { value: '9000000' },
    });
    fireEvent.change(screen.getByLabelText('Reason for change'), {
      target: { value: 'Increase after review' },
    });
    fireEvent.click(screen.getByRole('button', { name: 'Save policy' }));

    await waitFor(() =>
      expect(put).toHaveBeenCalledWith('/admin/policies', {
        policy: { ...POLICY, flatFeeUsdMicros: 12345679 },
        previousDaySettledVolumeUsdMicros: 9000000,
        reason: 'Increase after review',
      }),
    );
    expect(await screen.findByText('9')).toBeInTheDocument();
    expect(await screen.findByRole('status')).toHaveTextContent('Policy saved for chain 84532, epoch 9.');
  });

  it('shows a server validation error verbatim without a client-side verdict', async () => {
    put.mockRejectedValueOnce(new ApiError('policy epoch 8 must exceed stored epoch 8', 400));
    renderPage();
    await lookupPolicy();
    await screen.findByDisplayValue(String(POLICY.flatFeeUsdMicros));
    fireEvent.change(screen.getByLabelText('Reason for change'), { target: { value: 'Attempt update' } });
    fireEvent.click(screen.getByRole('button', { name: 'Save policy' }));

    expect(await screen.findByRole('alert')).toHaveTextContent(
      'policy epoch 8 must exceed stored epoch 8',
    );
    expect(screen.queryByText(/Policy saved for chain/)).not.toBeInTheDocument();
  });
});
