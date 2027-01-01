import { PaymentRow } from '../components/ui';
import { MerchantSearchPage, merchantSearchList } from '../components/ui/merchant-search-field';
import { renderPageQueryState } from '../components/ui/page-query-state';
import { pageById } from '../config/nav';
import { text } from '../config/text';
import { usePaymentSearch } from '../lib/api/hooks';
import type { Payment } from '../lib/api/types';

// Invoices (packet F2): the retired pageInvoices() — every payment
// as a payment row without the split rail, the project name resolved
// from the projects list, and the create button under the list. Same
// reads as the retired reloadCore(): /api/payments and /api/projects.
export function InvoicesPage() {
  const page = pageById('invoices');
  const paymentSearch = usePaymentSearch(page.permission);
  const { paymentsQ, projectsQ, search } = paymentSearch;
  const t = text.money.invoices;
  const projects = projectsQ.data?.projects ?? [];
  const projectName = (id?: string) => projects.find((p) => p.id === id)?.name;

  if (paymentSearch.isLoading || paymentSearch.isError) {
    return renderPageQueryState(page, 'list', paymentSearch.isLoading, paymentSearch.refetch);
  }

  const payments = paymentsQ.data?.payments ?? [];
  const searchList = merchantSearchList(
    payments,
    search,
    'payment',
    t.empty,
    (payment: Payment) => (
      <PaymentRow payment={payment} projectName={projectName(payment.projectId)} />
    ),
  );

  return (
    <MerchantSearchPage
      page={page}
      panelTitle={t.panelTitle}
      panelSub={t.panelSub}
      list={searchList}
      primaryAction={{ label: t.create, pageId: 'create-invoice' }}
    />
  );
}
