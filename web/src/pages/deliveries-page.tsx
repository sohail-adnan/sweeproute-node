import { useState } from 'react';
import { StatusBadge } from '../components/ui/badge';
import { Button } from '../components/ui/button';
import { EmptyState } from '../components/ui/empty-state';
import { Panel } from '../components/ui/panel';
import { pageById } from '../config/nav';
import { fill, text } from '../config/text';
import { ListPage } from '../layouts/list-page';
import { ApiError } from '../lib/api/client';
import { useDeliveries, useProjects, useRetryDelivery } from '../lib/api/hooks';
import type { Project, WebhookDelivery } from '../lib/api/types';

// Deliveries (packet F4): the retired pageDeliveries() — one row
// per webhook message: the event (underscores as spaces) and the
// project name when the project is known, the tries line with the
// last reply code and last problem, the delivery status badge, and
// a Retry action on failed rows only. The retired retry re-rendered
// the page on success; the mutation's invalidation re-reads the
// list, and a failure lands on the status line under the list, as
// the retired page's did. Same reads as the retired page:
// /api/webhooks/deliveries plus reloadCore's /api/projects.
function deliveryTitle(d: WebhookDelivery, projects: Project[], t: typeof text.connect.deliveries): string {
  const event = String(d.eventType || 'event').replace(/_/g, ' ');
  const project = projects.find((x) => x.id === d.projectId);
  return project
    ? fill(t.titleFor, { event, name: project.name })
    : fill(t.titlePlain, { event });
}

function deliverySub(d: WebhookDelivery, t: typeof text.connect.deliveries): string {
  return (
    fill(t.tries, { attempts: d.attempts }) +
    (d.lastHttpStatus ? fill(t.withReply, { code: d.lastHttpStatus }) : t.withoutReply) +
    (d.lastError ? fill(t.lastProblem, { error: d.lastError }) : '')
  );
}

export function DeliveriesPage() {
  const page = pageById('deliveries');
  const t = text.connect.deliveries;
  const deliveriesQ = useDeliveries();
  const projectsQ = useProjects();
  const retry = useRetryDelivery();
  const [msg, setMsg] = useState('');

  const deliveries = deliveriesQ.data?.deliveries ?? [];
  const projects = projectsQ.data?.projects ?? [];

  const onRetry = (delivery: WebhookDelivery) => {
    retry.mutate(delivery.id, {
      onError: (err) => setMsg(err.message),
    });
  };

  return (
    <ListPage title={page.title} sub={page.sub}>
      <Panel title={t.panelTitle} sub={t.panelSub}>
        {deliveriesQ.isLoading ? (
          <p className="text-muted">{t.loading}</p>
        ) : deliveriesQ.isError ? (
          <p role="alert" className="font-bold text-danger">
            {deliveriesQ.error instanceof ApiError && deliveriesQ.error.status === 404
              ? text.money.loadError.switchedOff
              : fill(text.money.loadError.failed, { message: deliveriesQ.error.message })}
          </p>
        ) : deliveries.length === 0 ? (
          <EmptyState message={t.empty} />
        ) : (
          <div>
            {deliveries.map((d) => (
              <div
                key={d.id}
                className="flex items-start justify-between gap-4 border-b border-line py-3 last:border-b-0"
              >
                <div className="min-w-0">
                  <div className="font-bold wrap-anywhere">{deliveryTitle(d, projects, t)}</div>
                  <div className="text-sm text-muted wrap-anywhere">{deliverySub(d, t)}</div>
                  {d.status === 'failed' ? (
                    <div className="mt-2 flex flex-wrap gap-2">
                      <Button variant="primary" size="sm" onClick={() => onRetry(d)}>
                        {t.retry}
                      </Button>
                    </div>
                  ) : null}
                </div>
                <div className="flex-none">
                  <StatusBadge status={d.status} />
                </div>
              </div>
            ))}
          </div>
        )}
        <p className="mt-2 text-sm text-muted" role="status">
          {msg}
        </p>
      </Panel>
    </ListPage>
  );
}
