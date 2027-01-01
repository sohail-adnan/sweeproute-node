import { StatusBadge, EmptyState, LedgerRow, Panel, OptionalFeatureQueryContent } from '../components/ui';
import { pageById } from '../config/nav';
import { text } from '../config/text';
import { ListPage } from '../layouts/list-page';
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
        <OptionalFeatureQueryContent query={alertsQ} loadingMessage={t.loading}>
          {alerts.length === 0 ? (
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
        </OptionalFeatureQueryContent>
      </Panel>
    </ListPage>
  );
}
