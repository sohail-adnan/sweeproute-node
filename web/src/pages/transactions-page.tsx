import { PaymentRow, Panel } from '../components/ui';
import { MerchantSearchList } from '../components/ui/merchant-search-field';
import { renderPageQueryState } from '../components/ui/page-query-state';
import { pageById } from '../config/nav';
import { fill, text } from '../config/text';
import { ListPage } from '../layouts/list-page';
import { usePaymentListSearch } from '../lib/api/hooks';
import { formatTokenUnits } from '../lib/utils';

// Transactions (packet F2): the retired pageTransactions() — every
// payment as a payment row WITH the split rail, and, when any
// payment is fully paid, the paid-totals line summed from the saved
// records in smallest units (BigInt, digit-guarded, exactly as the
// retired code summed them) in the first paid payment's token.
const DIGITS = /^\d+$/;

export function TransactionsPage() {
  const page = pageById('transactions');
  const paymentSearch = usePaymentListSearch(page.permission);
  const { search } = paymentSearch;
  const t = text.money.transactions;

  if (paymentSearch.isLoading || paymentSearch.isError) {
    return renderPageQueryState(page, 'list', paymentSearch.isLoading, paymentSearch.refetch);
  }

  const { payments, projectName } = paymentSearch;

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
        <MerchantSearchList
          items={payments}
          search={search}
          kind="payment"
          emptyMessage={t.empty}
          renderItem={(payment) => (
            <PaymentRow payment={payment} projectName={projectName(payment.projectId)} withSplit />
          )}
        />
      </Panel>
    </ListPage>
  );
}
