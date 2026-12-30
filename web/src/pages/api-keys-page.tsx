import { useState } from 'react';
import { StatusBadge } from '../components/ui/badge';
import { Button } from '../components/ui/button';
import { ConfirmDialog } from '../components/ui/confirm-dialog';
import { EmptyState } from '../components/ui/empty-state';
import { ErrorNote } from '../components/ui/error-note';
import { LedgerRow } from '../components/ui/ledger-row';
import { Panel } from '../components/ui/panel';
import { pageById } from '../config/nav';
import { fill, text } from '../config/text';
import { ListPage } from '../layouts/list-page';
import { useProjects, useRotateApiKey } from '../lib/api/hooks';
import type { Project } from '../lib/api/types';

type RowNotice = { kind: 'key'; value: string } | { kind: 'error'; value: string };

// API keys (packet F4): the retired pageApiKeys() — one row per
// merchant project with its key state, and a Rotate action per row.
// The retired row collected the rotation confirmation with
// window.confirm; the framework asks with the standard ConfirmDialog
// (the same words, the F3-recorded adaptation) and shows the new key
// once, in the row, exactly where the retired row showed it. The
// second panel is the retired merchant-API explainer, three ledger
// rows, unchanged. Same read as the retired reloadCore():
// /api/projects.
export function ApiKeysPage() {
  const page = pageById('api-keys');
  const t = text.connect.apiKeys;
  const projectsQ = useProjects();
  const rotate = useRotateApiKey();

  const [notices, setNotices] = useState<Record<string, RowNotice>>({});
  const [confirmFor, setConfirmFor] = useState<Project | null>(null);

  if (projectsQ.isLoading) {
    return (
      <ListPage title={page.title} sub={page.sub}>
        <p className="text-muted">{text.common.loading}</p>
      </ListPage>
    );
  }

  if (projectsQ.isError) {
    return (
      <ListPage title={page.title} sub={page.sub}>
        <ErrorNote
          title={text.common.errorTitle}
          body={text.common.errorBody}
          retryLabel={text.common.retry}
          onRetry={() => {
            void projectsQ.refetch();
          }}
        />
      </ListPage>
    );
  }

  const projects = projectsQ.data?.projects ?? [];

  const onRotate = (project: Project) => {
    rotate.mutate(project.id, {
      onSuccess: (res) =>
        setNotices((prev) => ({ ...prev, [project.id]: { kind: 'key', value: res.apiKey } })),
      onError: (err) =>
        setNotices((prev) => ({ ...prev, [project.id]: { kind: 'error', value: err.message } })),
    });
  };

  return (
    <ListPage title={page.title} sub={page.sub}>
      <Panel title={t.panelTitle} sub={t.panelSub}>
        {projects.length === 0 ? (
          <EmptyState message={t.empty} />
        ) : (
          <div>
            {projects.map((project) => {
              const notice = notices[project.id];
              return (
                <div
                  key={project.id}
                  className="flex items-start justify-between gap-4 border-b border-line py-3 last:border-b-0"
                >
                  <div className="min-w-0">
                    <div className="font-bold wrap-anywhere">{project.name}</div>
                    <div className="text-sm text-muted wrap-anywhere">
                      {project.disabledAt ? t.removedSub : t.activeSub}
                    </div>
                    <div className="mt-2 flex flex-wrap gap-2">
                      <Button variant="ghost" size="sm" onClick={() => setConfirmFor(project)}>
                        {t.rotate}
                      </Button>
                    </div>
                    <div role="status">
                      {notice?.kind === 'key' ? (
                        <div className="mt-2">
                          <p>
                            <strong>{t.secretTitle}</strong>
                          </p>
                          <p className="wrap-anywhere">{notice.value}</p>
                        </div>
                      ) : notice?.kind === 'error' ? (
                        <p className="font-bold text-danger">{notice.value}</p>
                      ) : null}
                    </div>
                  </div>
                  <div className="flex-none">
                    <StatusBadge status={project.disabledAt ? 'cancelled' : 'live'} />
                  </div>
                </div>
              );
            })}
          </div>
        )}
      </Panel>

      <Panel title={t.apiPanelTitle} sub={t.apiPanelSub}>
        <div>
          <LedgerRow label={t.createInvoiceRow} sub={t.createInvoiceSub} />
          <LedgerRow label={t.checkoutRow} sub={t.checkoutSub} />
          <LedgerRow label={t.removedRow} sub={t.removedSub2} />
        </div>
      </Panel>

      <ConfirmDialog
        open={confirmFor !== null}
        onOpenChange={(open) => {
          if (!open) setConfirmFor(null);
        }}
        title={t.rotateTitle}
        body={confirmFor ? fill(t.rotateBody, { name: confirmFor.name }) : ''}
        confirmLabel={t.rotate}
        cancelLabel={t.rotateCancel}
        danger
        onConfirm={() => {
          if (confirmFor) onRotate(confirmFor);
        }}
      />
    </ListPage>
  );
}
