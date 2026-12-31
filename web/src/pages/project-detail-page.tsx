import { useNavigate, useParams } from 'react-router-dom';
import { ReadState } from '../components/ui/read-state';
import { pageById } from '../config/nav';
import { StatusBadge } from '../components/ui/badge';
import { useProject } from '../lib/api/hooks';
import type { ProjectDetail } from '../lib/api/types';
import { Panel } from '../components/ui/panel';
import { Button } from '../components/ui/button';
import { LedgerRow } from '../components/ui/ledger-row';
import { ListPage } from '../layouts/list-page';
import { fill, text } from '../config/text';

// Project detail (story N3): one project, read through
// GET /api/projects/{id}. The backend route existed since F3 —
// tenant-scoped, gated on the project read permission — but no
// screen bound it (the route-coverage registry carried it as a
// gap); this screen completes the surface the story names. It is
// a read surface: the actions on a project (remove, make active,
// rotate its key, set its webhook and sweep settings) stay on the
// screens that already own them, and this page links back to the
// Projects list they hang from. The loading and refusal states
// render through the shared ReadState component, as the cloud
// screens do since story C6.
export function ProjectDetailPage() {
  const { id = '' } = useParams<{ id: string }>();
  const navigate = useNavigate();
  const projectQ = useProject(id);
  const t = text.merchants.detail;

  const project: ProjectDetail | undefined = projectQ.data?.project;
  const status = projectQ.isLoading ? 'loading' : projectQ.isError || !project ? 'error' : 'ready';

  return (
    <ListPage
      title={t.title}
      sub={t.sub}
      actions={
        <Button variant="ghost" onClick={() => navigate(pageById('projects').path)}>
          {t.back}
        </Button>
      }
    >
      <Panel title={t.panelTitle} sub={t.panelSub}>
        <ReadState
          status={status}
          loadingText={text.common.loading}
          loadFailedText={t.loadFailed}
          errorMessage={projectQ.error?.message}
        />
        {project ? (
          <div>
            <LedgerRow label={project.name}>
              <StatusBadge status={project.disabledAt ? 'cancelled' : 'live'} />
            </LedgerRow>
            <LedgerRow label={t.wallet}>{project.recipientAddress}</LedgerRow>
            <LedgerRow label={t.webhook}>{project.webhookUrl || t.webhookNotSet}</LedgerRow>
            <LedgerRow label={t.feePayerLabel}>
              {project.feePayerMode === 'customer_pays' ? t.feePayer.customerPays : t.feePayer.merchantAbsorbs}
            </LedgerRow>
            <LedgerRow label={t.markup}>
              {fill(t.markupLine, { markup: String(Number(project.operatorFeeBps || 0) / 100) })}
            </LedgerRow>
            <LedgerRow label={t.created}>{new Date(project.createdAt).toLocaleString()}</LedgerRow>
          </div>
        ) : null}
      </Panel>
    </ListPage>
  );
}
