// THE one API client (DESIGN section 6). This is the only module in the
// frontend allowed to call fetch — eslint enforces it. Every call goes
// through here so credentials, the error shape and the session-refresh
// behaviour exist exactly once.
//
// Semantics reproduce the retired web/app.js api() helper exactly:
// same-origin credentials, JSON in/out, the shared { "error": ... }
// shape becomes an ApiError carrying the HTTP status, and a 401 on a
// non-auth route triggers one POST /api/auth/refresh and one retry.
//
// Story U1 adds the two session-expiry behaviours on the ONE session
// system per edition: on the node, a 401 that the refresh exchange
// cannot repair means the session ended, so the browser is sent to
// the login screen with the current page as the return target; on
// the cloud edition, calls carry the in-memory admin token (see
// cloud-session.ts). C-AUTH Part 2 (cloud issue 246) narrows the
// cloud rule: the session ends ONLY when the credential check itself
// (GET /admin/credential-health — the route the login proves the
// token against, and the one admin route every admin identity may
// read) answers 401. A 401 from any other path does NOT clear the
// token and does NOT redirect: another path's 401 can come from a
// different gate than the admin gate (the shared shell's
// node-vocabulary status call was answered by the Worker's
// API-token gate, which refuses the admin token by design), so it
// proves nothing about the admin credential — the call simply fails
// on its screen with the server's own error. A 403 likewise never
// touches the session: it is a policy denial, rendered on the
// screen as a not-permitted state. The auth routes themselves never
// redirect — the login and reset screens show their own honest
// errors.

import { edition } from '../../editions';
import { clearCloudSession, cloudAdminToken } from './cloud-session';

export class ApiError extends Error {
  readonly status: number;
  readonly fieldErrors: Record<string, string>;

  constructor(message: string, status: number, fieldErrors: Record<string, string> = {}) {
    super(message);
    this.name = 'ApiError';
    this.status = status;
    this.fieldErrors = fieldErrors;
  }
}

interface RequestOptions {
  method?: string;
  body?: unknown;
}

/** The edition's mount prefix with no trailing slash: '' on the
 *  node edition (basename '/', served at the origin root) and
 *  '/admin' on the cloud edition. This redirect leaves the router
 *  (a raw window.location navigation), so it must carry the prefix
 *  itself — defect D2: at the origin root, '/login' is the cloud
 *  Worker's API namespace, not the console's login screen. */
function mountPrefix(basename: string): string {
  return basename === '/' ? '' : basename;
}

/** The in-app path for a full browser path under an edition
 *  basename: the mount prefix stripped, so the value handed to the
 *  router (as the login screen's `next`) is never prefixed twice. */
function inAppPath(pathname: string, basename: string): string {
  const prefix = mountPrefix(basename);
  if (prefix && (pathname === prefix || pathname.startsWith(prefix + '/'))) {
    return pathname.slice(prefix.length) || '/';
  }
  return pathname;
}

/** The page to return to after re-login, for a browser location
 *  under an edition basename: the current in-app path. Only a
 *  same-origin path is ever produced, and the login screen itself
 *  is never a return target. */
export function returnTargetFrom(pathname: string, search: string, basename: string): string {
  const here = inAppPath(pathname, basename) + search;
  return here.startsWith('/login') ? '/' : here;
}

/** The full URL the browser is sent to when a session expires, for
 *  a browser location under an edition basename — the edition's
 *  login screen, at its real mounted path, with the in-app return
 *  target attached — or null when the browser is already on the
 *  login screen. On the node edition (basename '/') the result is
 *  byte-for-byte the URL this redirect has always produced. */
export function sessionExpiredRedirectUrl(
  pathname: string,
  search: string,
  basename: string,
): string | null {
  if (inAppPath(pathname, basename).startsWith('/login')) {
    return null;
  }
  const next = encodeURIComponent(returnTargetFrom(pathname, search, basename));
  return `${mountPrefix(basename)}/login?next=${next}&reason=expired`;
}

/** The page to return to after re-login: the current in-app path.
 *  Only a same-origin path is ever produced, and the login screen
 *  itself is never a return target. */
export function returnTarget(): string {
  return returnTargetFrom(window.location.pathname, window.location.search, edition.basename);
}

function sessionExpiredRedirect(): void {
  if (typeof window === 'undefined') {
    return;
  }
  const url = sessionExpiredRedirectUrl(
    window.location.pathname,
    window.location.search,
    edition.basename,
  );
  if (url) {
    window.location.assign(url);
  }
}

async function request<T>(path: string, options: RequestOptions = {}, retried = false): Promise<T> {
  const token = cloudAdminToken();
  const headers: Record<string, string> = { 'Content-Type': 'application/json' };
  if (token) {
    headers.Authorization = `Bearer ${token}`;
  }
  const resp = await fetch(path, {
    credentials: 'same-origin',
    method: options.method ?? 'GET',
    headers,
    body: options.body === undefined ? undefined : JSON.stringify(options.body),
  });
  const data = (await resp.json().catch(() => ({}))) as {
    error?: string;
    fieldErrors?: unknown;
  };
  const fieldErrors: Record<string, string> = {};
  if (data.fieldErrors && typeof data.fieldErrors === 'object' && !Array.isArray(data.fieldErrors)) {
    for (const [field, message] of Object.entries(data.fieldErrors)) {
      if (typeof message === 'string') fieldErrors[field] = message;
    }
  }
  if (resp.status === 401 && token) {
    // Cloud edition (C-AUTH Part 2, cloud issue 246): only the
    // credential check's own 401 ends the session — that answer
    // proves the admin token itself was refused by the admin gate.
    // Drop the token; the login screen and the session gate handle
    // the navigation, exactly as before. Any other path's 401 keeps
    // the token and throws the same ApiError without clearing or
    // redirecting: the session is alive, the call failed, and the
    // screen shows why.
    if (path.startsWith('/admin/credential-health')) {
      clearCloudSession();
    }
    throw new ApiError(data.error || 'Request failed with code ' + resp.status, resp.status, fieldErrors);
  }
  if (resp.status === 401 && !retried && !path.startsWith('/api/auth/')) {
    const refreshed = await fetch('/api/auth/refresh', {
      method: 'POST',
      credentials: 'same-origin',
      headers: { 'Content-Type': 'application/json' },
      body: '{}',
    }).catch(() => null);
    if (refreshed && refreshed.ok) {
      return request<T>(path, options, true);
    }
    // Node edition: the refresh exchange could not repair the
    // session — it has expired. Send the browser to login with the
    // intended page attached instead of leaving a dead screen.
    if (path.startsWith('/api/')) {
      sessionExpiredRedirect();
    }
  }
  if (!resp.ok) {
    throw new ApiError(data.error || 'Request failed with code ' + resp.status, resp.status, fieldErrors);
  }
  return data as T;
}

export const api = {
  get<T>(path: string): Promise<T> {
    return request<T>(path);
  },
  post<T>(path: string, body?: unknown): Promise<T> {
    return request<T>(path, { method: 'POST', body: body ?? {} });
  },
  put<T>(path: string, body?: unknown): Promise<T> {
    return request<T>(path, { method: 'PUT', body: body ?? {} });
  },
  delete<T>(path: string, body?: unknown): Promise<T> {
    return request<T>(path, { method: 'DELETE', body });
  },
};
