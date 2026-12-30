// The cloud edition's session holder (story U1). The cloud's auth
// shape is a bearer admin token resolved by the Worker's admin
// identity list — there are no cloud accounts, passwords or
// sessions. Following the cloud admin console's existing rule, the
// token is kept in memory in this tab only: it is never written to
// browser web storage, a cookie or the page state of any
// screen, so a hard refresh, a closed tab or the log-out button all
// end the session. The node edition never sets it (the node session
// is the HttpOnly cookie pair), so the shared client sends no
// Authorization header there.

let adminToken: string | null = null;

export function setCloudAdminToken(token: string | null): void {
  adminToken = token && token.trim() ? token.trim() : null;
}

export function cloudAdminToken(): string | null {
  return adminToken;
}

export function hasCloudSession(): boolean {
  return adminToken !== null;
}

export function clearCloudSession(): void {
  adminToken = null;
}
