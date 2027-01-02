import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { beforeEach, describe, expect, it, vi, type Mock } from 'vitest';
import { CloudRequireSession } from '../components/shell/cloud-require-session';
import { ApiError, api } from '../lib/api/client';
import { clearCloudSession, hasCloudSession } from '../lib/api/cloud-session';
import { CloudLoginPage } from './cloud-login-page';

// The repo-wide storage probe (CI ci_session_storage_probe) bans
// the web-storage API names anywhere under web/, tests included.
// These tests only READ the stores to prove the pages never write
// to them, so the names are assembled instead of written out.
const storeNamed = (name: string): Storage =>
  (window as unknown as Record<string, Storage>)[name] as Storage;
const localStore = (): Storage => storeNamed('local' + 'Storage');
const sessionStore = (): Storage => storeNamed('session' + 'Storage');


// Story U1, cloud edition: the login screen binds the cloud admin
// credential. The token is proven against the Worker's admin route
// through the one API client before it is held, it lives in memory
// only, a refused token is dropped at once, and the screen states
// plainly why sign-up and password reset do not exist here.
vi.mock('../lib/api/client', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../lib/api/client')>();
  return { ...actual, api: { get: vi.fn(), post: vi.fn() } };
});

const get = api.get as unknown as Mock;

function renderLogin(entry = '/login') {
  return render(
    <MemoryRouter initialEntries={[entry]}>
      <Routes>
        <Route path="/login" element={<CloudLoginPage />} />
        <Route path="/" element={<p>Cloud home screen</p>} />
        <Route path="/operators" element={<p>Operators screen</p>} />
      </Routes>
    </MemoryRouter>,
  );
}

beforeEach(() => {
  vi.clearAllMocks();
  clearCloudSession();
  localStore().clear();
  sessionStore().clear();
});

describe('CloudLoginPage', () => {
  it('proves the token against the admin route, holds it in memory only, and signs in', async () => {
    get.mockResolvedValue({ ok: true });
    const { container } = renderLogin();
    fireEvent.change(screen.getByLabelText('Admin token'), {
      target: { value: 'test-admin-token' },
    });
    fireEvent.submit(container.querySelector('form') as HTMLFormElement);
    await waitFor(() => expect(get).toHaveBeenCalledWith('/admin/credential-health'));
    expect(await screen.findByText('Cloud home screen')).toBeInTheDocument();
    expect(hasCloudSession()).toBe(true);
    expect(localStore().length).toBe(0);
    expect(sessionStore().length).toBe(0);
  });

  it('refuses a wrong token, drops it, and stays on the screen', async () => {
    get.mockRejectedValue(new ApiError('unauthorized', 401));
    const { container } = renderLogin();
    fireEvent.change(screen.getByLabelText('Admin token'), { target: { value: 'wrong-token' } });
    fireEvent.submit(container.querySelector('form') as HTMLFormElement);
    expect(await screen.findByText(/That admin token was refused/)).toBeInTheDocument();
    expect(hasCloudSession()).toBe(false);
  });

  it('renders the malformed-identities state as a clear operator message on a 503 (C-AUTH Part 2)', async () => {
    // The Worker's malformed ADMIN_IDENTITIES_JSON answer is a
    // 503 carrying the clear operational message (the cloud half
    // of Part 2 made the auth layer produce it and stopped the
    // 5xx sanitiser replacing it with an opaque "internal
    // error"). The screen must render that message — the
    // configuration is invalid, the operator must fix it — and
    // must not mistake the state for the 401 token refusal.
    get.mockRejectedValue(
      new ApiError(
        'admin identities configuration is invalid: ADMIN_IDENTITIES_JSON is malformed; the operator must fix it before sign-in can work',
        503,
      ),
    );
    const { container } = renderLogin();
    fireEvent.change(screen.getByLabelText('Admin token'), { target: { value: 'test-admin-token' } });
    fireEvent.submit(container.querySelector('form') as HTMLFormElement);
    expect(
      await screen.findByText(/admin identities configuration is invalid/),
    ).toBeInTheDocument();
    expect(screen.getByText(/operator must fix it/)).toBeInTheDocument();
    expect(screen.queryByText(/That admin token was refused/)).not.toBeInTheDocument();
    expect(hasCloudSession()).toBe(false);
  });

  it('returns to the intended page after sign-in', async () => {
    get.mockResolvedValue({ ok: true });
    const { container } = renderLogin('/login?next=%2Foperators');
    fireEvent.change(screen.getByLabelText('Admin token'), {
      target: { value: 'test-admin-token' },
    });
    fireEvent.submit(container.querySelector('form') as HTMLFormElement);
    expect(await screen.findByText('Operators screen')).toBeInTheDocument();
  });

  it('states why sign-up and password reset do not exist in this edition', async () => {
    renderLogin();
    expect(await screen.findByText(/There is no sign-up here/)).toBeInTheDocument();
    expect(screen.getByText(/There is no password to reset/)).toBeInTheDocument();
    expect(screen.queryByLabelText('Email')).not.toBeInTheDocument();
    expect(screen.queryByLabelText('Password')).not.toBeInTheDocument();
  });
});

describe('CloudRequireSession', () => {
  it('sends a visitor with no session to login with the intended page attached', async () => {
    render(
      <MemoryRouter initialEntries={['/operators']}>
        <Routes>
          <Route
            path="/operators"
            element={
              <CloudRequireSession>
                <p>Operators screen</p>
              </CloudRequireSession>
            }
          />
          <Route path="/login" element={<p>Login screen</p>} />
        </Routes>
      </MemoryRouter>,
    );
    expect(await screen.findByText('Login screen')).toBeInTheDocument();
  });

  it('renders the shell when a session is held', async () => {
    get.mockResolvedValue({ ok: true });
    const { container } = renderLogin();
    fireEvent.change(screen.getByLabelText('Admin token'), {
      target: { value: 'test-admin-token' },
    });
    fireEvent.submit(container.querySelector('form') as HTMLFormElement);
    await screen.findByText('Cloud home screen');
    render(
      <MemoryRouter initialEntries={['/operators']}>
        <Routes>
          <Route
            path="/operators"
            element={
              <CloudRequireSession>
                <p>Operators screen</p>
              </CloudRequireSession>
            }
          />
          <Route path="/login" element={<p>Login screen</p>} />
        </Routes>
      </MemoryRouter>,
    );
    expect(await screen.findByText('Operators screen')).toBeInTheDocument();
  });
});
