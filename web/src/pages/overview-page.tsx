import { useQueries } from '@tanstack/react-query';
import { useNavigate } from 'react-router-dom';
import { SplitRail } from '../components/ui/amount-display';
import { Button } from '../components/ui/button';
import { Checklist, type ChecklistItem } from '../components/ui/checklist';
import { ErrorNote } from '../components/ui/error-note';
import { LedgerRow } from '../components/ui/ledger-row';
import { PageHead } from '../components/ui/page-head';
import { Panel } from '../components/ui/panel';
import { StatCard } from '../components/ui/stat-card';
import { fill, text } from '../config/text';
import { pageById } from '../config/nav';
import { api } from '../lib/api/client';
import { queryKeys, useOverview, usePayments, useProjects } from '../lib/api/hooks';
import type { SweepSettingsResponse } from '../lib/api/types';
import { formatTokenUnits } from '../lib/utils';

// The Overview page — the migration baseline (MIGRATION section 1):
// the PR 316 setup checklist and the current page content, composed
// ONLY of library parts (rule 3), with every string from the central
// text module (rule 4) and data only through the api hooks (DESIGN
// section 6). Done-rules and sums are faithful ports of
// setupChecklist() / pageOverview() from the retired app.js.
const DIGITS = /^\d+$/;

function chainName(chainId: number | undefined): string {
  if (chainId === undefined) return text.common.unavailable;
  return text.chains.names[chainId] ?? fill(text.chains.fallback, { id: chainId });
}

export function OverviewPage() {
  const navigate = useNavigate();
  const overviewQ = useOverview();
  const projectsQ = useProjects();
  const paymentsQ = usePayments();

  const projects = projectsQ.data?.projects ?? [];
  const payments = paymentsQ.data?.payments ?? [];
  const activeProjects = projects.filter((p) => !p.disabledAt);

  // The checklist's sweep step is proven per project, as in the retired
  // code: done when any active project has saved sweep settings. A read
  // that fails proves nothing — the step stays open.
  const sweepQueries = useQueries({
    queries: activeProjects.map((p) => ({
      queryKey: queryKeys.sweepSettings(p.id),
      queryFn: () => api.get<SweepSettingsResponse>('/api/projects/' + encodeURIComponent(p.id) + '/sweep-settings'),
    })),
  });

  const page = pageById('overview');

  if (overviewQ.isLoading || projectsQ.isLoading || paymentsQ.isLoading) {
    return (
      <>
        <PageHead title={page.title} sub={page.sub} />
        <p className="text-muted">{text.common.loading}</p>
      </>
    );
  }

  if (overviewQ.isError || projectsQ.isError || paymentsQ.isError) {
    return (
      <>
        <PageHead title={page.title} sub={page.sub} />
        <ErrorNote
          title={text.common.errorTitle}
          body={text.common.errorBody}
          retryLabel={text.common.retry}
          onRetry={() => {
            void overviewQ.refetch();
            void projectsQ.refetch();
            void paymentsQ.refetch();
          }}
        />
      </>
    );
  }

  const steps = text.overview.checklist.steps;
  const hasProject = projects.length > 0;
  const webhookSet = activeProjects.some((p) => typeof p.webhookUrl === 'string' && p.webhookUrl.trim() !== '');
  const sweepSet = sweepQueries.some((q) => (q.data?.settings.length ?? 0) > 0);
  const go = (id: string) => () => navigate(pageById(id).path);
  const items: ChecklistItem[] = [
    { id: 'project', label: steps.project.label, hint: steps.project.hint, done: hasProject, actionLabel: steps.project.action, onAction: go('projects') },
    { id: 'webhook', label: steps.webhook.label, hint: steps.webhook.hint, done: webhookSet, actionLabel: steps.webhook.action, onAction: go('webhooks') },
    { id: 'apiKey', label: steps.apiKey.label, hint: steps.apiKey.hint, done: hasProject, actionLabel: steps.apiKey.action, onAction: go('api-keys') },
    { id: 'sweep', label: steps.sweep.label, hint: steps.sweep.hint, done: sweepSet, actionLabel: steps.sweep.action, onAction: go('sweep-settings') },
    { id: 'invoice', label: steps.invoice.label, hint: steps.invoice.hint, done: payments.length > 0, actionLabel: steps.invoice.action, onAction: go('create-invoice') },
    { id: 'payment', label: steps.payment.label, hint: steps.payment.hint, done: payments.some((p) => p.status === 'complete'), actionLabel: steps.payment.action, onAction: go('transactions') },
  ];
  const doneCount = items.filter((i) => i.done).length;

  const paid = payments.filter((p) => p.status === 'complete');
  const sum = (key: 'operatorFee' | 'platformFee') =>
    paid.reduce((acc, p) => acc + (DIGITS.test(String(p[key] ?? '')) ? BigInt(p[key] as string) : 0n), 0n);
  const dec = paid.length ? paid[0].tokenDecimals : null;
  const sym = paid.length && paid[0].tokenSymbol ? paid[0].tokenSymbol : text.common.unavailable;
  const commission = (key: 'operatorFee' | 'platformFee') => {
    const formatted = formatTokenUnits(sum(key).toString(), dec);
    return formatted === text.common.unavailable || sym === text.common.unavailable
      ? text.common.unavailable
      : formatted + ' ' + sym;
  };
  const stats: Array<[string, string]> = [
    [text.overview.stats.activeMerchants, String(activeProjects.length)],
    [text.overview.stats.projects, String(projects.length)],
    [text.overview.stats.recentPayments, String(payments.length)],
    [text.overview.stats.paidPayments, String(paid.length)],
    [text.overview.stats.operatorCommission, commission('operatorFee')],
    [text.overview.stats.platformCommission, commission('platformFee')],
  ];

  const latest = payments[0];
  const tenant = overviewQ.data?.tenant ?? {};
  const node = text.overview.thisNode;

  return (
    <>
      <PageHead title={page.title} sub={page.sub} />
      <Panel
        title={text.overview.checklist.title}
        sub={
          doneCount === items.length
            ? text.overview.checklist.allDone
            : fill(text.overview.checklist.progress, { done: doneCount, total: items.length })
        }
      >
        <Checklist items={items} doneLabel={text.common.done} toDoLabel={text.common.toDo} />
      </Panel>

      <div className="mb-4 flex flex-wrap gap-3">
        {stats.map(([label, value]) => (
          <StatCard key={label} label={label} value={value} />
        ))}
      </div>

      <Panel title={text.overview.latestSplit.title} sub={text.overview.latestSplit.sub}>
        {latest ? (
          <>
            <SplitRail payment={latest} />
            <p className="text-sm text-muted">
              {fill(text.overview.latestSplit.orderLine, {
                orderId: latest.orderId ?? '',
                chain: chainName(latest.chainId),
              })}
            </p>
            <div className="mt-3 flex flex-wrap gap-2">
              <Button variant="primary" onClick={go('create-invoice')}>
                {text.overview.latestSplit.createInvoice}
              </Button>
              <Button variant="ghost" onClick={go('transactions')}>
                {text.overview.latestSplit.seeAll}
              </Button>
            </div>
          </>
        ) : (
          <>
            <p className="text-muted">{text.overview.latestSplit.empty}</p>
            <div className="mt-3">
              <Button variant="primary" onClick={go('create-invoice')}>
                {text.overview.latestSplit.createInvoice}
              </Button>
            </div>
          </>
        )}
      </Panel>

      <Panel title={node.title}>
        <div>
          <LedgerRow label={node.business}>{tenant.name ?? node.nameUnavailable}</LedgerRow>
          <LedgerRow label={node.mode}>
            {(tenant.mode ? node.modes[tenant.mode] : undefined) ?? node.modeUnavailable}
          </LedgerRow>
          <LedgerRow label={node.platformFee}>{node.platformFeeValue}</LedgerRow>
          <LedgerRow label={node.operatorFeeWallet}>{tenant.operatorCollector ?? node.operatorFeeWalletUnset}</LedgerRow>
          <LedgerRow label={node.moneySafety}>{node.moneySafetyValue}</LedgerRow>
        </div>
      </Panel>
    </>
  );
}
