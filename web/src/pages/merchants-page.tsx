import { useState } from 'react';
import { useNavigate } from 'react-router-dom';
import { StatusBadge } from '../components/ui/badge';
import { Button } from '../components/ui/button';
import { ConfirmDialog } from '../components/ui/confirm-dialog';
import { EmptyState } from '../components/ui/empty-state';
import { ErrorNote } from '../components/ui/error-note';
import { Panel } from '../components/ui/panel';
import { pageById } from '../config/nav';
import { fill, text } from '../config/text';
import { ListPage } from '../layouts/list-page';
import { useDisableProject, useEnableProject, usePayments, useProjects } from '../lib/api/hooks';
import type { Payment, Project } from '../lib/api/types';
import { formatTokenUnits } from '../lib/utils';

const DIGITS = /^\d+$/;

// The retired merchantRow() commission: the operator fees of this
// project's fully paid payments, summed as integers (non-numeric
// values skipped), formatted at the first paid payment's decimals.
function commissionLine(project: Project, payments: Payment[]): string {
  const paidHere = payments.filter((pay) => pay.projectId === project.id && pay.status === 'complete');
  let commission = 0n;
  for (const pay of paidHere) {
    if (DIGITS.test(String(pay.operatorFee || ''))) {
      commission += BigInt(pay.operatorFee as string);
    }
  }
  const dec = paidHere.length ? paidHere[0].tokenDecimals : null;
  const feePayer =
    project.feePayerMode === 'customer_pays'
      ? text.merchants.list.feePayerCustomer
      : text.merchants.list.feePayerMerchant;
  return fill(text.merchants.list.feeLine, {
    feePayer,
    markup: String(Number(project.operatorFeeBps || 0) / 100),
    commission: formatTokenUnits(commission.toString(), dec),
  });
}

// All merchants (packet F3): the retired pageMerchants() — one row
// per project with its wallet, fee mode, markup and operator
// commission so far, a Remove / Make active action per row and the
// Add merchant button under the list. The retired row collected the
// removal confirmation with window.confirm and then re-rendered the
// page over the server's answer; the framework asks with the
// standard ConfirmDialog (the same words) and keeps the server's
// message readable under the row, as the F2 sweeps status line does.
// Same reads as the retired reloadCore(): /api/projects and
// /api/payments.
export function MerchantsPage() {
  const page = pageById('merchants');
  const navigate = useNavigate();
  const projectsQ = useProjects();
  const paymentsQ = usePayments();
  const disableProject = useDisableProject();
  const enableProject = useEnableProject();
  const t = text.merchants.list;

  const [messages, setMessages] = useState<Record<string, string>>({});
  const [confirmFor, setConfirmFor] = useState<Project | null>(null);

  if (projectsQ.isLoading || paymentsQ.isLoading) {
    return (
      <ListPage title={page.title} sub={page.sub}>
        <p className="text-muted">{text.common.loading}</p>
      </ListPage>
    );
  }

  if (projectsQ.isError || paymentsQ.isError) {
    return (
      <ListPage title={page.title} sub={page.sub}>
        <ErrorNote
          title={text.common.errorTitle}
          body={text.common.errorBody}
          retryLabel={text.common.retry}
          onRetry={() => {
            void projectsQ.refetch();
            void paymentsQ.refetch();
          }}
        />
      </ListPage>
    );
  }

  const projects = projectsQ.data?.projects ?? [];
  const payments = paymentsQ.data?.payments ?? [];

  const setMessage = (projectId: string, message: string) =>
    setMessages((prev) => ({ ...prev, [projectId]: message }));

  const onEnable = (project: Project) => {
    enableProject.mutate(project.id, {
      onSuccess: (res) => setMessage(project.id, res.message),
      onError: (err) => setMessage(project.id, err.message),
    });
  };

  const onDisable = (project: Project) => {
    disableProject.mutate(project.id, {
      onSuccess: (res) => setMessage(project.id, res.message),
      onError: (err) => setMessage(project.id, err.message),
    });
  };

  return (
    <ListPage title={page.title} sub={page.sub}>
      <Panel title={t.panelTitle} sub={t.panelSub}>
        {projects.length === 0 ? (
          <EmptyState message={t.empty} />
        ) : (
          <div>
            {projects.map((project) => (
              <div
                key={project.id}
                className="flex items-start justify-between gap-4 border-b border-line py-3 last:border-b-0"
              >
                <div className="min-w-0">
                  <div className="font-bold wrap-anywhere">{project.name}</div>
                  <div className="text-sm text-muted wrap-anywhere">
                    {fill(t.wallet, { address: project.recipientAddress })}
                  </div>
                  <div className="text-sm text-muted wrap-anywhere">
                    {commissionLine(project, payments)}
                  </div>
                  <div className="mt-2 flex flex-wrap gap-2">
                    {project.disabledAt ? (
                      <Button variant="ghost" size="sm" onClick={() => onEnable(project)}>
                        {t.makeActive}
                      </Button>
                    ) : (
                      <Button variant="danger" size="sm" onClick={() => setConfirmFor(project)}>
                        {t.remove}
                      </Button>
                    )}
                  </div>
                  <p className="text-sm text-muted" role="status">
                    {messages[project.id] ?? ''}
                  </p>
                </div>
                <div className="flex-none">
                  <StatusBadge status={project.disabledAt ? 'cancelled' : 'live'} />
                </div>
              </div>
            ))}
          </div>
        )}
        <div className="mt-3 flex flex-wrap gap-2">
          <Button variant="primary" onClick={() => navigate(pageById('add-merchant').path)}>
            {t.addMerchant}
          </Button>
        </div>
      </Panel>

      <ConfirmDialog
        open={confirmFor !== null}
        onOpenChange={(open) => {
          if (!open) setConfirmFor(null);
        }}
        title={t.removeTitle}
        body={confirmFor ? fill(t.removeBody, { name: confirmFor.name }) : ''}
        confirmLabel={t.remove}
        cancelLabel={t.removeCancel}
        danger
        onConfirm={() => {
          if (confirmFor) onDisable(confirmFor);
        }}
      />
    </ListPage>
  );
}
