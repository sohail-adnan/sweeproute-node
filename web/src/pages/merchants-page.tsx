import { StatusBadge, Button, MutationButton, ConfirmDialog } from '../components/ui';
import { useState } from 'react';
import { MerchantSearchPage, merchantSearchList } from '../components/ui/merchant-search-field';
import { renderPageQueryState } from '../components/ui/page-query-state';
import { pageById } from '../config/nav';
import { fill, text } from '../config/text';
import {
  useDisableProject,
  useEnableProject,
  usePaymentListSearch,
} from '../lib/api/hooks';
import type { Payment, Project } from '../lib/api/types';
import { formatTokenUnits } from '../lib/utils';
import { Link } from 'react-router-dom';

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
// /api/payments. Packet S2 adds the per-row View project link: the
// rows are project records, so each row links to that project's
// detail screen, its path built from the registry exactly as the
// Projects screen builds it.
export function MerchantsPage() {
  const page = pageById('merchants');
  const paymentSearch = usePaymentListSearch(page.permission);
  const { search } = paymentSearch;
  const disableProject = useDisableProject();
  const enableProject = useEnableProject();
  const t = text.merchants.list;

  const [messages, setMessages] = useState<Record<string, string>>({});
  const [confirmFor, setConfirmFor] = useState<Project | null>(null);

  if (paymentSearch.isLoading || paymentSearch.isError) {
    return renderPageQueryState(page, 'list', paymentSearch.isLoading, paymentSearch.refetch);
  }

  const { projects, payments } = paymentSearch;

  const setMessage = (projectId: string, message: string) =>
    setMessages((prev) => ({ ...prev, [projectId]: message }));

  const onProjectAction = (project: Project, action: typeof enableProject) => {
    action.mutate(project.id, {
      onSuccess: (res) => setMessage(project.id, res.message),
      onError: (err) => setMessage(project.id, err.message),
    });
  };
  const searchList = merchantSearchList(
    projects,
    search,
    'project',
    t.empty,
    (project: Project) => (
      <div className="flex items-start justify-between gap-4 border-b border-line py-3 last:border-b-0">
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
              <MutationButton
                variant="ghost"
                size="sm"
                onClick={() => onProjectAction(project, enableProject)}
              mutation={enableProject}
              labels={t.enableAction}>
                {t.makeActive}
              </MutationButton>
            ) : (
              <Button variant="danger" size="sm" onClick={() => setConfirmFor(project)}>
                {t.remove}
              </Button>
            )}
            <Button asChild variant="ghost" size="sm">
              <Link
                to={pageById('project-detail').path.replace(
                  ':id',
                  encodeURIComponent(project.id),
                )}
              >
                {text.merchants.projects.view}
              </Link>
            </Button>
          </div>
          <p className="text-sm text-muted" role="status">
            {messages[project.id] ?? ''}
          </p>
        </div>
        <div className="flex-none">
          <StatusBadge status={project.disabledAt ? 'cancelled' : 'live'} />
        </div>
      </div>
    ),
  );
  const confirmRemoval = () => {
    if (confirmFor) onProjectAction(confirmFor, disableProject);
  };
  const confirmDialogProps = {
    open: confirmFor !== null,
    onOpenChange: (open: boolean) => {
      if (!open) setConfirmFor(null);
    },
    title: t.removeTitle,
    body: confirmFor ? fill(t.removeBody, { name: confirmFor.name }) : '',
    confirmLabel: t.remove,
    cancelLabel: t.removeCancel,
    danger: true,
    onConfirm: confirmRemoval,
    action: { mutation: disableProject, labels: t.removeAction },
  };

  return (
    <>
      <MerchantSearchPage
        page={page}
        panelTitle={t.panelTitle}
        panelSub={t.panelSub}
        list={searchList}
        primaryAction={{ label: t.addMerchant, pageId: 'add-merchant' }}
      />
      <ConfirmDialog {...confirmDialogProps} />
    </>
  );
}
