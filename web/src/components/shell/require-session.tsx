import { useEffect, useRef, type ReactNode } from 'react';
import { Navigate, useLocation } from 'react-router-dom';
import { text } from '../../config/text';
import { CheckoutPage } from '../../layouts/checkout-page';
import { useRefreshSession, useSetupStatus } from '../../lib/api/hooks';

// The boot gate for the signed-in shell (packet F1) — the retired
// shell's boot() sequence as a component. Signed-in state comes from
// the server, never from browser storage: setup-status reports the
// session user; when it instead reports a presented refresh cookie,
// one refresh exchange is attempted; with no session the visitor is
// sent to Setup (node not initialized) or Login (initialized), and a
// failed probe falls back to Login — the retired showAuth() fallback.
// Story U1: the Login redirect carries the intended page as ?next=,
// so an expired session returns the user to where they were after
// re-login instead of always landing on the overview.
export function RequireSession({ children }: { children: ReactNode }) {
  const status = useSetupStatus();
  const refresh = useRefreshSession();
  const refreshTried = useRef(false);
  const location = useLocation();
  const loginTarget = `/login?next=${encodeURIComponent(location.pathname + location.search)}`;

  const data = status.data;
  const needsRefresh = Boolean(data && !data.user && data.canRefresh);
  useEffect(() => {
    if (needsRefresh && !refreshTried.current) {
      refreshTried.current = true;
      refresh.mutate();
    }
  }, [needsRefresh, refresh]);

  // After the refresh exchange the probe is invalidated and refetched;
  // keep waiting until that refetch lands, so the redirect decision is
  // made on the fresh answer, never on the stale no-user one.
  const waitingForRefresh =
    needsRefresh && (!refreshTried.current || refresh.isPending || status.isFetching);
  if (status.isPending || waitingForRefresh) {
    return (
      <CheckoutPage>
        <p className="text-muted">{text.common.loading}</p>
      </CheckoutPage>
    );
  }
  if (status.isError) {
    return <Navigate to={loginTarget} replace />;
  }
  if (data?.user) {
    return <>{children}</>;
  }
  return <Navigate to={data?.initialized ? loginTarget : '/setup'} replace />;
}
