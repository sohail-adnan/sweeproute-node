import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { beforeEach, describe, expect, it, vi, type Mock } from 'vitest';
import { ApiError, api } from '../lib/api/client';
import { SweepsPage } from './sweeps-page';

// The rendered behaviour is the retired pageSweeps(): the trigger
// form and its two answers, the batch rows with their lifecycle
// actions, and the one status line. The retired prompts are inline
// forms here; the wire calls are asserted exactly.
vi.mock('../lib/api/client', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../lib/api/client')>();
  return { ...actual, api: { get: vi.fn(), post: vi.fn() } };
});

const get = api.get as unknown as Mock;
const post = api.post as unknown as Mock;

const QUEUED = {
  id: '12345678-abcd-4abc-8abc-0123456789ab',
  chainId: 84532,
  status: 'queued',
  calldata: '0xdeadbeef',
  totalGross: '20000000',
  txHash: null,
  itemCount: 2,
};
const SUBMITTED = {
  id: '87654321-abcd-4abc-8abc-0123456789ab',
  chainId: 97,
  status: 'submitted',
  calldata: null,
  totalGross: '10000000',
  txHash: '0xhashfromwallet',
  itemCount: 1,
};
const FAILED = {
  id: 'aaaaaaaa-abcd-4abc-8abc-0123456789ab',
  chainId: 84532,
  status: 'failed',
  calldata: null,
  totalGross: '5000000',
  txHash: null,
  itemCount: 1,
};

function renderSweeps() {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={queryClient}>
      <MemoryRouter initialEntries={['/sweeps']}>
        <Routes>
          <Route path="/sweeps" element={<SweepsPage />} />
        </Routes>
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

beforeEach(() => {
  vi.clearAllMocks();
  get.mockImplementation((path: string) => {
    if (path === '/api/sweeps') return Promise.resolve({ batches: [QUEUED, SUBMITTED, FAILED] });
    return Promise.reject(new Error('unexpected ' + path));
  });
  Object.assign(navigator, {
    clipboard: { writeText: vi.fn().mockResolvedValue(undefined) },
  });
});

describe('SweepsPage', () => {
  it('renders the retired panels, batch rows and per-status actions', async () => {
    renderSweeps();
    expect(await screen.findByText('Batch 12345678 on Base Sepolia testnet')).toBeInTheDocument();
    expect(screen.getByText('2 deposit(s), total 20000000 smallest units.')).toBeInTheDocument();
    expect(screen.getByText('Batch 87654321 on BNB Smart Chain testnet')).toBeInTheDocument();
    expect(
      screen.getByText('1 deposit(s), total 10000000 smallest units. Transaction 0xhashfromwallet'),
    ).toBeInTheDocument();
    expect(screen.getByText('Queued')).toBeInTheDocument();
    expect(screen.getByText('Submitted')).toBeInTheDocument();
    expect(screen.getByText('Failed')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Copy sweep data' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Mark submitted' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Mark confirmed' })).toBeInTheDocument();
    expect(screen.getAllByRole('button', { name: 'Requeue if it failed' })).toHaveLength(3);
  });

  it('queues a batch and reports it on the status line', async () => {
    post.mockResolvedValue({ queued: true, batch: QUEUED });
    const { container } = renderSweeps();
    await screen.findByText('Batch 12345678 on Base Sepolia testnet');
    fireEvent.submit(container.querySelector('form') as HTMLFormElement);
    await waitFor(() => expect(post).toHaveBeenCalledWith('/api/sweeps/trigger', { chainId: 84532 }));
    expect(
      await screen.findByText('Sweep batch queued. Sign and send it from your wallet, then mark it submitted.'),
    ).toBeInTheDocument();
  });

  it('reports when nothing is ready to sweep', async () => {
    post.mockResolvedValue({ queued: false, batch: null });
    const { container } = renderSweeps();
    await screen.findByText('Batch 12345678 on Base Sepolia testnet');
    fireEvent.submit(container.querySelector('form') as HTMLFormElement);
    expect(
      await screen.findByText('No confirmed payments are ready to sweep on this network yet.'),
    ).toBeInTheDocument();
  });

  it('copies the sweep data and says so', async () => {
    renderSweeps();
    await screen.findByText('Batch 12345678 on Base Sepolia testnet');
    fireEvent.click(screen.getByRole('button', { name: 'Copy sweep data' }));
    expect(await screen.findByText('Sweep data copied for batch 12345678.')).toBeInTheDocument();
    expect(navigator.clipboard.writeText).toHaveBeenCalledWith('0xdeadbeef');
  });

  it('marks a batch submitted with the trimmed hash from the inline form', async () => {
    post.mockResolvedValue({ status: 'submitted' });
    renderSweeps();
    await screen.findByText('Batch 12345678 on Base Sepolia testnet');
    fireEvent.click(screen.getByRole('button', { name: 'Mark submitted' }));
    const input = await screen.findByLabelText('Paste the transaction hash you sent from your wallet:');
    fireEvent.change(input, { target: { value: '  0xsenthash  ' } });
    fireEvent.submit(input.closest('form') as HTMLFormElement);
    await waitFor(() =>
      expect(post).toHaveBeenCalledWith('/api/sweeps/12345678-abcd-4abc-8abc-0123456789ab/submitted', {
        txHash: '0xsenthash',
      }),
    );
  });

  it('marks a submitted batch confirmed with its own hash', async () => {
    post.mockResolvedValue({ status: 'confirmed' });
    renderSweeps();
    await screen.findByText('Batch 87654321 on BNB Smart Chain testnet');
    fireEvent.click(screen.getByRole('button', { name: 'Mark confirmed' }));
    await waitFor(() =>
      expect(post).toHaveBeenCalledWith('/api/sweeps/87654321-abcd-4abc-8abc-0123456789ab/confirmed', {
        txHash: '0xhashfromwallet',
      }),
    );
  });

  it('requeues with the reason from the inline form, default filled', async () => {
    post.mockResolvedValue({ status: 'failed_requeued' });
    renderSweeps();
    await screen.findByText('Batch aaaaaaaa on Base Sepolia testnet');
    const buttons = screen.getAllByRole('button', { name: 'Requeue if it failed' });
    fireEvent.click(buttons[2]);
    const input = (await screen.findByLabelText(
      'Why did it fail? This note is saved with the batch.',
    )) as HTMLInputElement;
    expect(input.value).toBe('reverted or dropped');
    fireEvent.submit(input.closest('form') as HTMLFormElement);
    await waitFor(() =>
      expect(post).toHaveBeenCalledWith('/api/sweeps/aaaaaaaa-abcd-4abc-8abc-0123456789ab/requeue', {
        reason: 'reverted or dropped',
      }),
    );
  });

  it('shows the retired empty note when there are no batches', async () => {
    get.mockImplementation((path: string) => {
      if (path === '/api/sweeps') return Promise.resolve({ batches: [] });
      return Promise.reject(new Error('unexpected ' + path));
    });
    renderSweeps();
    expect(
      await screen.findByText('No sweep batches yet. Queue one above when payments are confirmed.'),
    ).toBeInTheDocument();
  });

  it('shows the switched-off line when the route answers 404', async () => {
    get.mockRejectedValue(new ApiError('route not found', 404));
    renderSweeps();
    expect(
      await screen.findByText('This part is switched off on this node, so there is nothing to show here.'),
    ).toBeInTheDocument();
  });
});
