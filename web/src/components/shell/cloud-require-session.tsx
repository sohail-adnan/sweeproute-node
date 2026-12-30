import type { ReactNode } from 'react';
import { Navigate, useLocation } from 'react-router-dom';
import { hasCloudSession } from '../../lib/api/cloud-session';

// The cloud edition's boot gate (story U1). The cloud session is
// the in-memory admin token (cloud-session.ts): present means the
// credential was proven against the Worker's admin route at login;
// absent — first visit, hard refresh, after logout, after a 401
// cleared it — the visitor goes to the cloud login screen with the
// intended page attached, and lands back here after signing in.
export function CloudRequireSession({ children }: { children: ReactNode }) {
  const location = useLocation();
  if (hasCloudSession()) {
    return <>{children}</>;
  }
  const next = encodeURIComponent(location.pathname + location.search);
  return <Navigate to={`/login?next=${next}`} replace />;
}
