import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi, type Mock } from 'vitest';
import { ApiError, api } from '../lib/api/client';
import { CloudRegionsPage } from './cloud-regions-page';

vi.mock('../lib/api/client', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../lib/api/client')>();
  return { ...actual, api: { get: vi.fn(), post: vi.fn(), put: vi.fn(), delete: vi.fn() } };
});

const get = api.get as unknown as Mock;
const put = api.put as unknown as Mock;
const del = api.delete as unknown as Mock;

function renderPage() {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={queryClient}>
      <CloudRegionsPage />
    </QueryClientProvider>,
  );
}

async function loadOperator() {
  fireEvent.change(screen.getByLabelText('Operator ID'), { target: { value: 'op-1' } });
  fireEvent.click(screen.getByRole('button', { name: 'Show switches' }));
}

beforeEach(() => {
  vi.clearAllMocks();
  get.mockImplementation((path: string) => {
    if (path.startsWith('/admin/region-switches')) {
      return Promise.resolve({
        operatorId: 'op-1',
        switches: [
          { region: 'upi', enabled: true },
          { region: 'sepa', enabled: false },
        ],
        effectiveOn: 'next_signed_config',
      });
    }
    return Promise.reject(new Error('unexpected ' + path));
  });
  put.mockResolvedValue({
    status: 'updated',
    operatorId: 'op-1',
    region: 'khqr',
    enabled: true,
    effectiveOn: 'next_signed_config',
  });
  del.mockResolvedValue({
    status: 'cleared',
    operatorId: 'op-1',
    region: 'upi',
    effectiveOn: 'next_signed_config',
  });
});

describe('CloudRegionsPage (story C3)', () => {
  it('shows decided on, decided off and undecided as three honest states', async () => {
    renderPage();
    await loadOperator();
    expect(await screen.findByText('upi')).toBeInTheDocument();
    expect(screen.getByText('On')).toBeInTheDocument();
    expect(screen.getByText('Off')).toBeInTheDocument();
    // The eleven regions the read did not list are undecided.
    expect(screen.getAllByText('Not decided')).toHaveLength(11);
    expect(get).toHaveBeenCalledWith('/admin/region-switches?operatorId=op-1');
  });

  it('sets a decision through the PUT route with the exact body', async () => {
    renderPage();
    await loadOperator();
    await screen.findByText('khqr');
    // The first Turn on button belongs to sepa, the decided-off row.
    fireEvent.click(screen.getAllByRole('button', { name: 'Turn on' })[0]);
    await waitFor(() =>
      expect(put).toHaveBeenCalledWith('/admin/region-switches', {
        operatorId: 'op-1',
        region: 'sepa',
        enabled: true,
      }),
    );
    expect(await screen.findByText(/Switch updated/)).toBeInTheDocument();
  });

  it('clears a decision through the DELETE route so the region is undecided again', async () => {
    renderPage();
    await loadOperator();
    await screen.findByText('upi');
    fireEvent.click(screen.getAllByRole('button', { name: 'Clear decision' })[0]);
    await waitFor(() =>
      expect(del).toHaveBeenCalledWith('/admin/region-switches', {
        operatorId: 'op-1',
        region: 'upi',
      }),
    );
    expect(await screen.findByText(/Decision cleared/)).toBeInTheDocument();
    // Micro-interaction 10: the clear button itself shows the
    // drawn-checkmark success state (its success label from the
    // central text table), not only the page result line.
    const clearedButton = screen.getByRole('button', { name: /Cleared/ });
    expect(clearedButton.querySelector('.button-check-draw')).toBeInTheDocument();
  });

  it('renders a 403 read denial as a not-permitted state, not a load failure (C-AUTH Part 2)', async () => {
    get.mockImplementation((path: string) => {
      if (path.startsWith('/admin/region-switches')) {
        return Promise.reject(new ApiError('admin role may not use this route', 403));
      }
      return Promise.reject(new Error('unexpected ' + path));
    });
    renderPage();
    await loadOperator();
    expect(
      await screen.findByText(/not permitted to read region switches/),
    ).toBeInTheDocument();
    expect(screen.queryByText(/Could not load the switches/)).not.toBeInTheDocument();
  });

  it('shows a refused change honestly instead of a fake success', async () => {
    put.mockRejectedValueOnce(new ApiError('region switch mismatch', 409));
    renderPage();
    await loadOperator();
    await screen.findByText('khqr');
    fireEvent.click(screen.getAllByRole('button', { name: 'Turn on' })[0]);
    expect(await screen.findByRole('alert')).toHaveTextContent('region switch mismatch');
    expect(screen.queryByText(/Switch updated/)).not.toBeInTheDocument();
  });
});
