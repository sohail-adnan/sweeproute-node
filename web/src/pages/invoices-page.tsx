import { useNavigate } from 'react-router-dom';
import { Button } from '../components/ui/button';
import { EmptyState } from '../components/ui/empty-state';
import { ErrorNote } from '../components/ui/error-note';
import { PaymentRow } from '../components/ui/payment-row';
import { Panel } from '../components/ui/panel';
import { pageById } from '../config/nav';
import { text } from '../config/text';
import { ListPage } from '../layouts/list-page';
import { usePayments, useProjects } from '../lib/api/hooks';

// Invoices (packet F2): the retired pageInvoices() — every payment
// as a payment row without the split rail, the project name resolved
// from the projects list, and the create button under the list. Same
// reads as the retired reloadCore(): /api/payments and /api/projects.
export function InvoicesPage() {
  const page = pageById('invoices');
  const navigate = useNavigate();
  const paymentsQ = usePayments();
  const projectsQ = useProjects();
  const t = text.money.invoices;

  if (paymentsQ.isLoading || projectsQ.isLoading) {
    return (
      <ListPage title={page.title} sub={page.sub}>
        <p className="text-muted">{text.common.loading}</p>
      </ListPage>
    );
  }

  if (paymentsQ.isError || projectsQ.isError) {
    return (
      <ListPage title={page.title} sub={page.sub}>
        <ErrorNote
          title={text.common.errorTitle}
          body={text.common.errorBody}
          retryLabel={text.common.retry}
          onRetry={() => {
            void paymentsQ.refetch();
            void projectsQ.refetch();
          }}
        />
      </ListPage>
    );
  }

  const payments = paymentsQ.data?.payments ?? [];
  const projects = projectsQ.data?.projects ?? [];
  const projectName = (id?: string) => projects.find((p) => p.id === id)?.name;

  return (
    <ListPage title={page.title} sub={page.sub}>
      <Panel title={t.panelTitle} sub={t.panelSub}>
        {payments.length === 0 ? (
          <EmptyState message={t.empty} />
        ) : (
          <div>
            {payments.map((p) => (
              <PaymentRow key={p.id} payment={p} projectName={projectName(p.projectId)} />
            ))}
          </div>
        )}
        <div className="mt-3 flex flex-wrap gap-2">
          <Button variant="primary" onClick={() => navigate(pageById('create-invoice').path)}>
            {t.create}
          </Button>
        </div>
      </Panel>
    </ListPage>
  );
}
