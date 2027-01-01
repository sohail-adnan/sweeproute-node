import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi, type Mock } from 'vitest';
import { ApiError, api } from '../lib/api/client';
import { CloudDeploymentsPage } from './cloud-deployments-page';

vi.mock('../lib/api/client', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../lib/api/client')>();
  return { ...actual, api: { get: vi.fn(), post: vi.fn(), put: vi.fn(), delete: vi.fn() } };
});

const get = api.get as unknown as Mock;
const put = api.put as unknown as Mock;

const DEPLOYMENT = {
  chainId: 84532,
  factoryAddress: '0x1234567890abcdef1234567890abcdef12345678',
  initCodeHash: '0x' + 'ab'.repeat(32),
  feePolicySigner: '0x234567890abcdef1234567890abcdef123456789',
  platformCollector: '0x34567890abcdef1234567890abcdef1234567890',
  deployedAt: '2026-12-31 12:00:00',
};

function renderPage() {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={queryClient}>
      <CloudDeploymentsPage />
    </QueryClientProvider>,
  );
}

beforeEach(() => {
  vi.clearAllMocks();
  get.mockResolvedValue({ deployments: [DEPLOYMENT] });
  put.mockResolvedValue({
    status: 'updated',
    deployment: {
      ...DEPLOYMENT,
      chainId: 97,
      factoryAddress: '0xServerNormalizedFactory',
      deployedAt: 'server-time',
    },
  });
});

describe('CloudDeploymentsPage (story C4)', () => {
  it('renders every served deployment field without transforming it', async () => {
    renderPage();
    expect(await screen.findByText(DEPLOYMENT.factoryAddress)).toBeInTheDocument();
    expect(screen.getByText(String(DEPLOYMENT.chainId))).toBeInTheDocument();
    expect(screen.getByText(DEPLOYMENT.initCodeHash)).toBeInTheDocument();
    expect(screen.getByText(DEPLOYMENT.feePolicySigner)).toBeInTheDocument();
    expect(screen.getByText(DEPLOYMENT.platformCollector)).toBeInTheDocument();
    expect(screen.getByText(DEPLOYMENT.deployedAt)).toBeInTheDocument();
    expect(get).toHaveBeenCalledWith('/admin/deployments');
  });

  it('hands off from deployment skeletons to the served list', async () => {
    let resolveRead!: (value: { deployments: typeof DEPLOYMENT[] }) => void;
    get.mockReturnValueOnce(
      new Promise<{ deployments: typeof DEPLOYMENT[] }>((resolve) => {
        resolveRead = resolve;
      }),
    );
    const { container } = renderPage();
    expect(screen.getByRole('status', { name: 'Loading deployments…' })).toHaveAttribute('aria-busy', 'true');
    resolveRead({ deployments: [DEPLOYMENT] });
    expect(await screen.findByText(DEPLOYMENT.factoryAddress)).toBeInTheDocument();
    expect(container.querySelector('.skeleton-crossfade')).toBeInTheDocument();
  });

  it('sends deployment inputs and renders the stored row returned by the cloud', async () => {
    renderPage();
    await screen.findByText(DEPLOYMENT.factoryAddress);
    fireEvent.change(screen.getByLabelText('Chain ID'), { target: { value: '97' } });
    fireEvent.change(screen.getByLabelText('Factory address'), { target: { value: 'factory-input' } });
    fireEvent.change(screen.getByLabelText('Init code hash'), { target: { value: 'hash-input' } });
    fireEvent.change(screen.getByLabelText('Fee policy signer'), { target: { value: 'signer-input' } });
    fireEvent.change(screen.getByLabelText('Platform collector'), { target: { value: 'collector-input' } });
    fireEvent.click(screen.getByRole('button', { name: 'Save deployment' }));

    await waitFor(() =>
      expect(put).toHaveBeenCalledWith('/admin/deployments', {
        chainId: 97,
        factoryAddress: 'factory-input',
        initCodeHash: 'hash-input',
        feePolicySigner: 'signer-input',
        platformCollector: 'collector-input',
      }),
    );
    expect(await screen.findByText('0xServerNormalizedFactory')).toBeInTheDocument();
    expect(screen.getByText('server-time')).toBeInTheDocument();
    expect(await screen.findByRole('status')).toHaveTextContent('Deployment stored for chain 97.');
  });

  it('shows the cloud validation error verbatim and does not report success', async () => {
    put.mockRejectedValueOnce(new ApiError('factoryAddress cannot be zero', 400));
    renderPage();
    await screen.findByText(DEPLOYMENT.factoryAddress);
    fireEvent.change(screen.getByLabelText('Chain ID'), { target: { value: '97' } });
    fireEvent.change(screen.getByLabelText('Factory address'), { target: { value: '0x0' } });
    fireEvent.change(screen.getByLabelText('Init code hash'), { target: { value: 'hash' } });
    fireEvent.change(screen.getByLabelText('Fee policy signer'), { target: { value: 'signer' } });
    fireEvent.change(screen.getByLabelText('Platform collector'), { target: { value: 'collector' } });
    fireEvent.click(screen.getByRole('button', { name: 'Save deployment' }));

    expect(await screen.findByRole('alert')).toHaveTextContent('factoryAddress cannot be zero');
    expect(screen.queryByText('Deployment stored for chain 97.')).not.toBeInTheDocument();
  });
});
