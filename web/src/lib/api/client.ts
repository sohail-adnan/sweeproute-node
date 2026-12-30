// THE one API client (DESIGN section 6). This is the only module in the
// frontend allowed to call fetch — eslint enforces it. Every call goes
// through here so credentials, the error shape and the session-refresh
// behaviour exist exactly once.
//
// Semantics reproduce the retired web/app.js api() helper exactly:
// same-origin credentials, JSON in/out, the shared { "error": ... }
// shape becomes an ApiError carrying the HTTP status, and a 401 on a
// non-auth route triggers one POST /api/auth/refresh and one retry.

export class ApiError extends Error {
  readonly status: number;

  constructor(message: string, status: number) {
    super(message);
    this.name = 'ApiError';
    this.status = status;
  }
}

interface RequestOptions {
  method?: string;
  body?: unknown;
}

async function request<T>(path: string, options: RequestOptions = {}, retried = false): Promise<T> {
  const resp = await fetch(path, {
    credentials: 'same-origin',
    method: options.method ?? 'GET',
    headers: { 'Content-Type': 'application/json' },
    body: options.body === undefined ? undefined : JSON.stringify(options.body),
  });
  const data = (await resp.json().catch(() => ({}))) as { error?: string };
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
  }
  if (!resp.ok) {
    throw new ApiError(data.error || 'Request failed with code ' + resp.status, resp.status);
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
};
