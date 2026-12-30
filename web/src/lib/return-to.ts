// Return-to-intended-page (story U1). When a session ends, the
// login screen is opened with ?next=<the page the user was on>;
// after sign-in the user lands back there. The target is accepted
// only when it is a same-origin path inside this app — an absolute
// URL, a protocol-relative URL, or the login screen itself all fall
// back to the home page, so the parameter can never become an open
// redirect.

export function safeReturnTo(raw: string | null | undefined): string {
  if (!raw) return '/';
  if (!raw.startsWith('/') || raw.startsWith('//')) return '/';
  if (raw.startsWith('/login')) return '/';
  return raw;
}
