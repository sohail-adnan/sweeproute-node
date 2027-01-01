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
// cloud-session.ts) and a 401 clears it and does the same redirect.
// The auth routes themselves never redirect — the login and reset
// screens show their own honest errors.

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

/** The page to return to after re-login: the current in-app path.
 *  Only a same-origin path is ever produced, and the login screen
 *  itself is never a return target. */
export function returnTarget(): string {
  const here = window.location.pathname + window.location.search;
  return here.startsWith('/login') ? '/' : here;
}

function sessionExpiredRedirect(): void {
  if (typeof window === 'undefined' || window.location.pathname.startsWith('/login')) {
    return;
  }
  const next = encodeURIComponent(returnTarget());
  window.location.assign(`/login?next=${next}&reason=expired`);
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
    // Cloud edition: the admin token was refused — the session is
    // over. Drop the token and return to the login screen, keeping
    // the intended page for after re-login.
    clearCloudSession();
    if (!path.startsWith('/admin/credential-health')) {
      sessionExpiredRedirect();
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
