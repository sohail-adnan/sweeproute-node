import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { afterEach, beforeEach, describe, expect, it, vi, type Mock } from 'vitest';
import { api } from '../lib/api/client';
import { SecretsPage } from './secrets-page';

vi.mock('../lib/api/client', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../lib/api/client')>();
  return { ...actual, api: { get: vi.fn(), post: vi.fn(), put: vi.fn() } };
});

const get = api.get as unknown as Mock;
const post = api.post as unknown as Mock;
const put = api.put as unknown as Mock;

const SECRETS = [
  {
    name: 'webhook_signing',
    path: 'secret://file/webhook_signing',
    createdUnix: 1735600000,
    expiresUnix: null,
  },
  {
    name: 'relayer_token',
    path: 'secret://file/relayer_token',
    createdUnix: 1735600100,
    expiresUnix: null,
  },
];

function renderSecrets(initialEntry = '/secret-manager') {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={queryClient}>
      <MemoryRouter initialEntries={[initialEntry]}>
        <Routes>
          <Route path="/secret-manager" element={<SecretsPage />} />
          <Route path="/other" element={<div>Other page</div>} />
        </Routes>
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

beforeEach(() => {
  vi.clearAllMocks();
  get.mockImplementation((path: string) => {
    if (path.startsWith('/api/secrets')) {
      return Promise.resolve({
        secrets: SECRETS,
        total: SECRETS.length,
        limit: 25,
        offset: 0,
        badEntries: [],
      });
    }
    return Promise.reject(new Error('unexpected ' + path));
  });
});

afterEach(() => {
  vi.useRealTimers();
});

describe('SecretsPage', () => {
  it('lists secret entries by name and path masked by default without any value', async () => {
    renderSecrets();
    expect(await screen.findByText('webhook_signing')).toBeInTheDocument();
    expect(screen.getByText(/secret:\/\/file\/webhook_signing/)).toBeInTheDocument();
    expect(screen.getByText('relayer_token')).toBeInTheDocument();
    expect(screen.getAllByText('Masked')).toHaveLength(2);
    expect(screen.queryByTestId('revealed-value-webhook_signing')).not.toBeInTheDocument();
  });

  it('reveals a secret once after TOTP step-up and re-masks on timeout', async () => {
    post.mockResolvedValueOnce({
      name: 'webhook_signing',
      path: 'secret://file/webhook_signing',
      value: 'test-secret-value-alpha',
    });

    renderSecrets();
    await screen.findByText('webhook_signing');

    const revealButtons = screen.getAllByRole('button', { name: 'Reveal' });
    fireEvent.click(revealButtons[0]);

    const codeInput = await screen.findByLabelText('One-time code');
    fireEvent.change(codeInput, { target: { value: '123456' } });

    vi.useFakeTimers();
    fireEvent.click(screen.getByRole('button', { name: 'Reveal value' }));

    await act(async () => {
      await Promise.resolve();
    });

    expect(post).toHaveBeenCalledWith('/api/secrets/webhook_signing/reveal', {
      totpCode: '123456',
    });
    expect(screen.getByTestId('revealed-value-webhook_signing')).toHaveTextContent(
      'test-secret-value-alpha',
    );

    // Advance past 30s auto-re-mask timeout
    for (let i = 0; i < 31; i++) {
      await act(async () => {
        vi.advanceTimersByTime(1000);
      });
    }

    expect(screen.queryByTestId('revealed-value-webhook_signing')).not.toBeInTheDocument();
  });

  it('shows server refusal message when reveal is denied', async () => {
    post.mockRejectedValueOnce(new Error('operator_admin permission required for secret management'));

    renderSecrets();
    await screen.findByText('webhook_signing');

    fireEvent.click(screen.getAllByRole('button', { name: 'Reveal' })[0]);
    fireEvent.change(await screen.findByLabelText('One-time code'), {
      target: { value: '654321' },
    });
    fireEvent.click(screen.getByRole('button', { name: 'Reveal value' }));

    expect(
      await screen.findByText('operator_admin permission required for secret management'),
    ).toBeInTheDocument();
    expect(screen.queryByTestId('revealed-value-webhook_signing')).not.toBeInTheDocument();
  });

  it('updates a secret value without displaying the old value', async () => {
    put.mockResolvedValueOnce({
      name: 'webhook_signing',
      path: 'secret://file/webhook_signing',
      updated: true,
    });

    renderSecrets();
    await screen.findByText('webhook_signing');

    fireEvent.click(screen.getAllByRole('button', { name: 'Update' })[0]);
    expect(
      await screen.findByText('Enter the new secret value. The existing value is never displayed by this flow.'),
    ).toBeInTheDocument();

    const valueInput = screen.getByLabelText('New secret value');
    expect(valueInput).toHaveAttribute('type', 'password');
    fireEvent.change(valueInput, { target: { value: 'new-rotated-secret-value' } });
    fireEvent.click(screen.getByRole('button', { name: 'Save new value' }));

    await waitFor(() => {
      expect(put).toHaveBeenCalledWith('/api/secrets/webhook_signing', {
        value: 'new-rotated-secret-value',
      });
    });
    expect(
      await screen.findByText(
        'New value saved through the secret manager and recorded in the audit log.',
      ),
    ).toBeInTheDocument();
  });

  it('renders pagination controls when total exceeds page limit', async () => {
    get.mockImplementationOnce(() =>
      Promise.resolve({
        secrets: SECRETS,
        total: 30,
        limit: 25,
        offset: 0,
        badEntries: [],
      }),
    );

    renderSecrets();
    await screen.findByText('webhook_signing');
    expect(screen.getByText('Showing 1–2 of 30')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Previous' })).toBeDisabled();
    expect(screen.getByRole('button', { name: 'Next' })).toBeEnabled();
  });
});
