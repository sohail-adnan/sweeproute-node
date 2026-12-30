import { EmptyState } from '../components/ui/empty-state';
import { ErrorNote } from '../components/ui/error-note';
import { PaymentRow } from '../components/ui/payment-row';
import { Panel } from '../components/ui/panel';
import { pageById } from '../config/nav';
import { fill, text } from '../config/text';
import { ListPage } from '../layouts/list-page';
import { usePayments, useProjects } from '../lib/api/hooks';
import { formatTokenUnits } from '../lib/utils';

// Transactions (packet F2): the retired pageTransactions() — every
// payment as a payment row WITH the split rail, and, when any
// payment is fully paid, the paid-totals line summed from the saved
// records in smallest units (BigInt, digit-guarded, exactly as the
// retired code summed them) in the first paid payment's token.
const DIGITS = /^\d+$/;

export function TransactionsPage() {
  const page = pageById('transactions');
  const paymentsQ = usePayments();
  const projectsQ = useProjects();
  const t = text.money.transactions;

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

  const paid = payments.filter((p) => p.status === 'complete');
  let totals: string | null = null;
  if (paid.length) {
    const dec = paid[0].tokenDecimals;
    const sym =
      typeof paid[0].tokenSymbol === 'string' && paid[0].tokenSymbol
        ? paid[0].tokenSymbol
        : text.common.unavailable;
    const sum = (key: 'netAmount' | 'operatorFee' | 'platformFee') =>
      paid.reduce((acc, p) => acc + (DIGITS.test(String(p[key] ?? '')) ? BigInt(p[key] as string) : 0n), 0n);
    totals = fill(t.totals, {
      merchant: formatTokenUnits(sum('netAmount').toString(), dec),
      operator: formatTokenUnits(sum('operatorFee').toString(), dec),
      platform: formatTokenUnits(sum('platformFee').toString(), dec),
      symbol: sym,
    });
  }

  return (
    <ListPage title={page.title} sub={page.sub}>
      <Panel title={t.panelTitle} sub={t.panelSub}>
        {totals ? <p className="text-muted">{totals}</p> : null}
        {payments.length === 0 ? (
          <EmptyState message={t.empty} />
        ) : (
          <div>
            {payments.map((p) => (
              <PaymentRow key={p.id} payment={p} projectName={projectName(p.projectId)} withSplit />
            ))}
          </div>
        )}
      </Panel>
    </ListPage>
  );
}
