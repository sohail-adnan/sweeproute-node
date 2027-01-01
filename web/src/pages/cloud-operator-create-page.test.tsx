import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { beforeEach, describe, expect, it, vi, type Mock } from 'vitest';
import { ApiError, api } from '../lib/api/client';
import { CloudOperatorCreatePage } from './cloud-operator-create-page';

vi.mock('../lib/api/client', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../lib/api/client')>();
  return { ...actual, api: { get: vi.fn(), post: vi.fn(), put: vi.fn(), delete: vi.fn() } };
});

const post = api.post as unknown as Mock;
const get = api.get as unknown as Mock;
const OPERATOR = {
  id: '0x1111111111111111111111111111111111111111',
  name: 'North operator',
  operatorCollector: '0x1111111111111111111111111111111111111111',
  status: 'active',
  policyEpoch: 0,
  createdAt: '2026-12-31T12:00:00.000Z',
};

function renderPage() {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={queryClient}>
      <MemoryRouter>
        <CloudOperatorCreatePage />
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

beforeEach(() => {
  vi.clearAllMocks();
  get.mockResolvedValue({ operators: [], nextCursor: null });
  post.mockResolvedValue(OPERATOR);
});

describe('CloudOperatorCreatePage (story C1)', () => {
  it('posts the Worker request fields unchanged and shows the returned record id', async () => {
    renderPage();
    fireEvent.change(screen.getByLabelText('Operator name'), { target: { value: 'North operator' } });
    fireEvent.change(screen.getByLabelText('Operator collector address'), {
      target: { value: OPERATOR.operatorCollector },
    });
    fireEvent.click(screen.getByRole('button', { name: 'Create operator' }));
    await waitFor(() =>
      expect(post).toHaveBeenCalledWith('/admin/operators', {
        name: 'North operator',
        operatorCollector: OPERATOR.operatorCollector,
      }),
    );
    expect(await screen.findByText(`Operator created with ID ${OPERATOR.id}.`)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'View created operator' })).toBeInTheDocument();
  });

  it('shows served field validation beside the field and the server message', async () => {
    post.mockRejectedValueOnce(
      new ApiError('operatorCollector cannot be zero', 400, {
        operatorCollector: 'operatorCollector cannot be zero',
      }),
    );
    renderPage();
    fireEvent.change(screen.getByLabelText('Operator collector address'), { target: { value: '0x0' } });
    fireEvent.click(screen.getByRole('button', { name: 'Create operator' }));
    expect(await screen.findByRole('alert')).toHaveTextContent('operatorCollector cannot be zero');
  });

  it('turns the submit button into progress while the create request is pending', async () => {
    let resolve: (operator: typeof OPERATOR) => void = () => undefined;
    post.mockReturnValue(new Promise<typeof OPERATOR>((done) => (resolve = done)));
    renderPage();
    fireEvent.click(screen.getByRole('button', { name: 'Create operator' }));
    expect(screen.getByRole('button', { name: 'Creating operator…' })).toBeDisabled();
    resolve(OPERATOR);
    expect(await screen.findByRole('button', { name: 'Operator created' })).toBeInTheDocument();
  });
});
