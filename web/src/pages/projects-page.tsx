import { StatusBadge, Button, LedgerRow } from '../components/ui';
import { useNavigate } from 'react-router-dom';
import { MerchantSearchPage, merchantSearchList } from '../components/ui/merchant-search-field';
import { renderPageQueryState } from '../components/ui/page-query-state';
import { pageById } from '../config/nav';
import { fill, text } from '../config/text';
import { useMerchantSearch, useProjects } from '../lib/api/hooks';
import type { Project } from '../lib/api/types';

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
  const search = useMerchantSearch(page.permission);
  const t = text.merchants.projects;

  if (projectsQ.isLoading || projectsQ.isError) {
    return renderPageQueryState(page, 'list', projectsQ.isLoading, () => void projectsQ.refetch());
  }

  const projects = projectsQ.data?.projects ?? [];
  const searchList = merchantSearchList(
    projects,
    search,
    'project',
    t.empty,
    (project: Project) => (
      <LedgerRow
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
    ),
  );

  return (
    <MerchantSearchPage
      page={page}
      panelTitle={t.panelTitle}
      panelSub={t.panelSub}
      list={searchList}
      actions={
        <>
          <Button variant="primary" onClick={() => navigate(pageById('create-project').path)}>
            {t.create}
          </Button>
          <Button variant="ghost" onClick={() => navigate(pageById('sweep-settings').path)}>
            {t.sweepSettings}
          </Button>
        </>
      }
    />
  );
}
