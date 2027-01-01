import { afterEach, describe, expect, it, vi } from 'vitest';
import { api, ApiError, returnTarget, returnTargetFrom, sessionExpiredRedirectUrl } from './client';

afterEach(() => {
  vi.unstubAllGlobals();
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
