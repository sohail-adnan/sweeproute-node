import { useNavigate } from 'react-router-dom';
import { StatusBadge } from '../components/ui/badge';
import { Button } from '../components/ui/button';
import { EmptyState } from '../components/ui/empty-state';
import { ErrorNote } from '../components/ui/error-note';
import { LedgerRow } from '../components/ui/ledger-row';
import { Panel } from '../components/ui/panel';
import { pageById } from '../config/nav';
import { fill, text } from '../config/text';
import { ListPage } from '../layouts/list-page';
import { useProjects } from '../lib/api/hooks';

// All projects (packet F3): the retired pageProjects() — one ledger
// row per project with its wallet and webhook, the status badge, and
// the Create project and Sweep settings buttons under the list.
// Same read as the retired reloadCore(): /api/projects. Story N3
// adds the per-row View project button: it opens the project detail
// screen, which reads the one project through GET /api/projects/{id}.
export function ProjectsPage() {
  const page = pageById('projects');
  const navigate = useNavigate();
  const projectsQ = useProjects();
  const t = text.merchants.projects;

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

  return (
    <ListPage title={page.title} sub={page.sub}>
      <Panel title={t.panelTitle} sub={t.panelSub}>
        {projects.length === 0 ? (
          <EmptyState message={t.empty} />
        ) : (
          <div>
            {projects.map((project) => (
              <LedgerRow
                key={project.id}
                label={project.name}
                sub={fill(t.walletWebhook, {
                  address: project.recipientAddress,
                  webhook: project.webhookUrl || t.webhookNotSet,
                })}
              >
                <StatusBadge status={project.disabledAt ? 'cancelled' : 'live'} />
                <div className="mt-2">
                  <Button
                    variant="ghost"
                    size="sm"
                    onClick={() =>
                      navigate(
                        pageById('project-detail').path.replace(
                          ':id',
                          encodeURIComponent(project.id),
                        ),
                      )
                    }
                  >
                    {t.view}
                  </Button>
                </div>
              </LedgerRow>
            ))}
          </div>
        )}
        <div className="mt-3 flex flex-wrap gap-2">
          <Button variant="primary" onClick={() => navigate(pageById('create-project').path)}>
            {t.create}
          </Button>
          <Button variant="ghost" onClick={() => navigate(pageById('sweep-settings').path)}>
            {t.sweepSettings}
          </Button>
        </div>
      </Panel>
    </ListPage>
  );
}
