import { OptionalFeatureQueryContent, Panel, StatusBadge } from '../components/ui';
import { useState } from 'react';
import { MerchantSearchList } from '../components/ui/merchant-search-field';
import { pageById } from '../config/nav';
import { fill, text } from '../config/text';
import { ListPage } from '../layouts/list-page';
import { useDeliveries, useMerchantSearch, useProjects, useRetryDelivery } from '../lib/api/hooks';
import { MutationButton } from '../components/ui/button';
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


export function DeliveriesPage() {
  const page = pageById('deliveries');
  const t = text.connect.deliveries;
  const deliveriesQ = useDeliveries();
  const projectsQ = useProjects();
  const retry = useRetryDelivery();
  const search = useMerchantSearch(page.permission);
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
        <OptionalFeatureQueryContent query={deliveriesQ} loadingMessage={t.loading}>
          <MerchantSearchList
            items={deliveries}
            search={search}
            kind="delivery"
            emptyMessage={t.empty}
            renderItem={(d) => (
              <div className="flex items-start justify-between gap-4 border-b border-line py-3 last:border-b-0">
                <div className="min-w-0">
                  <div className="font-bold wrap-anywhere">{deliveryTitle(d, projects, t)}</div>
                  <div className="text-sm text-muted wrap-anywhere">{deliverySub(d, t)}</div>
                  {d.status === 'failed' ? (
                    <div className="mt-2 flex flex-wrap gap-2">
                      <MutationButton
                        variant="primary"
                        size="sm"
                        onClick={() => onRetry(d)}
                      mutation={retry}
                      labels={t.retryAction}>
                        {t.retry}
                      </MutationButton>
                    </div>
                  ) : null}
                </div>
                <div className="flex-none">
                  <StatusBadge status={d.status} />
                </div>
              </div>
              )}
          />
        </OptionalFeatureQueryContent>
        <p className="mt-2 text-sm text-muted" role="status">
          {msg}
        </p>
      </Panel>
    </ListPage>
  );
}

function deliverySub(d: WebhookDelivery, t: typeof text.connect.deliveries): string {
  return (
    fill(t.tries, { attempts: d.attempts }) +
    (d.lastHttpStatus ? fill(t.withReply, { code: d.lastHttpStatus }) : t.withoutReply) +
    (d.lastError ? fill(t.lastProblem, { error: d.lastError }) : '')
  );
}
