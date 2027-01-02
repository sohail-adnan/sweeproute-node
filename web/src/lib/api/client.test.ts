import { afterEach, describe, expect, it, vi } from 'vitest';
import { api, ApiError, returnTarget, returnTargetFrom, sessionExpiredRedirectUrl } from './client';
import { clearCloudSession, hasCloudSession, setCloudAdminToken } from './cloud-session';

afterEach(() => {
  vi.unstubAllGlobals();
  clearCloudSession();
});

describe('API validation errors', () => {
  it('preserves the Worker fieldErrors map on ApiError', async () => {
    vi.stubGlobal(
      'fetch',
      vi.fn().mockResolvedValue({
        ok: false,
        status: 400,
        json: async () => ({
          error: 'operatorCollector cannot be zero',
          fieldErrors: { operatorCollector: 'operatorCollector cannot be zero' },
        }),
      }),
    );

    await expect(api.post('/admin/operators', { name: 'Operator', operatorCollector: '0x0' }))
      .rejects.toMatchObject({
        message: 'operatorCollector cannot be zero',
        status: 400,
        fieldErrors: { operatorCollector: 'operatorCollector cannot be zero' },
      });
  });

  it('defaults fieldErrors to an empty map for existing ApiError callers', () => {
    expect(new ApiError('refused', 409).fieldErrors).toEqual({});
  });
});

// C-AUTH Part 2 (cloud issue 246): the cloud session rule. The
// session ends ONLY when the credential check itself
// (GET /admin/credential-health) answers 401. Every other answer —
// a 403 policy denial, or a 401 issued by a different gate on a
// non-credential-check path — leaves the token held and the session
// alive, and the call simply fails on its screen. Part 5's
// end-to-end walk builds on these names.
describe('cloud session rule (C-AUTH Part 2)', () => {
  function stubFetch(handler: (path: string) => { status: number; body?: unknown }) {
    vi.stubGlobal(
      'fetch',
      vi.fn(async (path: string) => {
        const { status, body } = handler(path);
        return {
          ok: status >= 200 && status < 300,
          status,
          json: async () => body ?? {},
        };
      }),
    );
  }

  it('credential-health 401 ends the session', async () => {
    setCloudAdminToken('test-admin-token');
    stubFetch(() => ({ status: 401, body: { error: 'invalid admin token' } }));
    await expect(api.get('/admin/credential-health')).rejects.toMatchObject({ status: 401 });
    expect(hasCloudSession()).toBe(false);
  });

  it('a 403 on another route does not end the session', async () => {
    setCloudAdminToken('test-admin-token');
    stubFetch(() => ({ status: 403, body: { error: 'admin role may not use this route' } }));
    await expect(api.get('/admin/region-switches?operatorId=op-1')).rejects.toMatchObject({
      status: 403,
    });
    expect(hasCloudSession()).toBe(true);
  });

  it('a 401 from a non-credential-check path does not end the session', async () => {
    // The Part 1 bounce, replayed: the Worker's API-token gate
    // answers the admin token with a 401 on the node-vocabulary
    // status path. That answer comes from a different gate than the
    // admin gate, so it must not clear the token either.
    setCloudAdminToken('test-admin-token');
    stubFetch(() => ({ status: 401, body: { error: 'invalid bearer token' } }));
    await expect(api.get('/api/cloud/status')).rejects.toMatchObject({ status: 401 });
    expect(hasCloudSession()).toBe(true);
  });

  it('the shell post-login sequence for a legacy session produces no session-ending response', async () => {
    // The exact sequence Part 1 recorded after a legacy sign-in,
    // replayed against the fixed rules: the credential check and
    // the operator list answer 200, the region-switches read is
    // answered (200 under the Part 2 policy row; a 403 would also
    // keep the session), and even the stray node-vocabulary status
    // call — were anything still to fire it — answers 401 from the
    // API-token gate. No step may end the session.
    setCloudAdminToken('test-admin-token');
    stubFetch((path) => {
      if (path.startsWith('/admin/credential-health')) return { status: 200, body: { credentialHealth: [] } };
      if (path.startsWith('/admin/region-switches')) return { status: 200, body: { switches: [] } };
      if (path.startsWith('/admin/operators')) return { status: 200, body: { operators: [] } };
      if (path.startsWith('/api/cloud/status')) return { status: 401, body: { error: 'invalid bearer token' } };
      return { status: 404, body: { error: 'route not found' } };
    });
    await expect(api.get('/admin/credential-health')).resolves.toBeDefined();
    expect(hasCloudSession()).toBe(true);
    await expect(api.get('/admin/operators?limit=500')).resolves.toBeDefined();
    expect(hasCloudSession()).toBe(true);
    await expect(api.get('/admin/region-switches?operatorId=op-1')).resolves.toBeDefined();
    expect(hasCloudSession()).toBe(true);
    await expect(api.get('/api/cloud/status')).rejects.toMatchObject({ status: 401 });
    expect(hasCloudSession()).toBe(true);
  });
});

// Defect D2: the session-expiry redirect leaves the router through
// window.location, so it builds its URL from the edition basename
// itself. These cases pin both editions: the node edition
// (basename '/') produces exactly the URLs it produced before the
// basename existed, and the cloud edition (basename '/admin')
// lands on the cloud login under /admin with an in-app (not
// double-prefixed) return target.
describe('session-expiry redirect (defect D2)', () => {
  it('keeps the node edition redirect at the origin root, unchanged', () => {
    expect(sessionExpiredRedirectUrl('/operators', '', '/')).toBe(
      '/login?next=%2Foperators&reason=expired',
    );
    expect(sessionExpiredRedirectUrl('/invoices', '?status=open', '/')).toBe(
      '/login?next=%2Finvoices%3Fstatus%3Dopen&reason=expired',
    );
    expect(returnTargetFrom('/operators', '', '/')).toBe('/operators');
  });

  it('never redirects from the node login screen, and never returns to it', () => {
    expect(sessionExpiredRedirectUrl('/login', '', '/')).toBeNull();
    expect(sessionExpiredRedirectUrl('/login', '?next=%2Foperators', '/')).toBeNull();
    expect(returnTargetFrom('/login', '', '/')).toBe('/');
  });

  it('sends a cloud session expiry to the cloud login under /admin', () => {
    expect(sessionExpiredRedirectUrl('/admin/operators', '', '/admin')).toBe(
      '/admin/login?next=%2Foperators&reason=expired',
    );
    expect(sessionExpiredRedirectUrl('/admin', '', '/admin')).toBe(
      '/admin/login?next=%2F&reason=expired',
    );
  });

  it('strips the /admin mount from the cloud return target instead of prefixing it twice', () => {
    expect(returnTargetFrom('/admin/operators', '', '/admin')).toBe('/operators');
    expect(returnTargetFrom('/admin/keys', '?tab=active', '/admin')).toBe('/keys?tab=active');
    expect(returnTargetFrom('/admin', '', '/admin')).toBe('/');
  });

  it('never redirects from the cloud login screen, and never returns to it', () => {
    expect(sessionExpiredRedirectUrl('/admin/login', '', '/admin')).toBeNull();
    expect(sessionExpiredRedirectUrl('/admin/login', '?next=%2Foperators', '/admin')).toBeNull();
    expect(returnTargetFrom('/admin/login', '', '/admin')).toBe('/');
  });

  it('resolves the live returnTarget() against the active (node) edition', () => {
    // The test environment builds the node edition (VITE_EDITION
    // unset), so the wrapper reads the real window location under
    // basename '/': the in-app path, query included, and never the
    // login screen.
    window.history.pushState({}, '', '/operators?status=active');
    expect(returnTarget()).toBe('/operators?status=active');
    window.history.pushState({}, '', '/login');
    expect(returnTarget()).toBe('/');
    window.history.pushState({}, '', '/');
  });
});
