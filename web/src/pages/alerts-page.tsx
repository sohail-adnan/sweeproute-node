import { StatusBadge } from '../components/ui/badge';
import { EmptyState } from '../components/ui/empty-state';
import { LedgerRow } from '../components/ui/ledger-row';
import { Panel } from '../components/ui/panel';
import { pageById } from '../config/nav';
import { fill, text } from '../config/text';
import { ListPage } from '../layouts/list-page';
import { ApiError } from '../lib/api/client';
import { useAlerts } from '../lib/api/hooks';

// Alerts (packet F4): the retired pageAlerts() — one ledger row per
// problem: the kind with its underscores as spaces, the message,
// and a Failed badge for a high-severity alert, Waiting for the
// rest. No alerts is the calm empty note, word for word.
export function AlertsPage() {
  const page = pageById('alerts');
  const t = text.overviewPages.alerts;
  const alertsQ = useAlerts();
  const alerts = alertsQ.data?.alerts ?? [];

  return (
    <ListPage title={page.title} sub={page.sub}>
      <Panel title={t.panelTitle} sub={t.panelSub}>
        {alertsQ.isLoading ? (
          <p className="text-muted">{t.loading}</p>
        ) : alertsQ.isError ? (
          <p role="alert" className="font-bold text-danger">
            {alertsQ.error instanceof ApiError && alertsQ.error.status === 404
              ? text.money.loadError.switchedOff
              : fill(text.money.loadError.failed, { message: alertsQ.error.message })}
          </p>
        ) : alerts.length === 0 ? (
          <EmptyState message={t.empty} />
        ) : (
          <div>
            {alerts.map((a, i) => (
              <LedgerRow
                key={a.kind + '-' + i}
                label={String(a.kind || 'alert').replace(/_/g, ' ')}
                sub={a.message || ''}
              >
                <StatusBadge status={a.severity === 'high' ? 'failed' : 'pending'} />
              </LedgerRow>
            ))}
          </div>
        )}
      </Panel>
    </ListPage>
  );
}
