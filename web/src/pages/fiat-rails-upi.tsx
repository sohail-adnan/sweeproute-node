import { Button, MutationButton } from '../components/ui/button';
import { FormField, Input, Select } from '../components/ui/form-field';
import {
  MerchantSearchField,
  merchantSearchEmptyMessage,
} from '../components/ui/merchant-search-field';
import { Panel } from '../components/ui/panel';
import { pageById } from '../config/nav';
import { ReadState } from '../components/ui/read-state';
import { fill, text } from '../config/text';
import { useState, type ReactNode } from 'react';

type SubmitEvent = { preventDefault: () => void };
import {
  useFiatInvoice,
  useFiatInvoices,
  useFiatRailAccounts,
  useFiatUpiAction,
  filterBySearch,
  useMerchantSearch,
} from '../lib/api/hooks';
import type { FiatInvoice, FiatRailAccount, SearchKind } from '../lib/api/types';
import { RowShell, readStatus } from './fiat-rails-shared';
import { ProjectPickerGate, useActiveProjects } from './form-shared';
import { SectionState } from './wallet-registry-shared';

// The UPI section of the Fiat rails console (story N5): the one
// DB-backed rail. Rail accounts and invoices bind the UPI routes
// in operator scope, or in one merchant project's scope when a
// project is picked (the project routes are merchant-only on the
// node; the operator's own scope is the unpicked state). The fee
// state is the invoice status itself, exactly as served: an
// invoice in fee_owed renders held and owed with the node's own
// confirmation-state sentence, never as confirmed — that rule is
// pinned by the page tests. Confirm and cancel ride the same
// action hook as account creation and attestation; after a
// refused confirm the list re-reads, so a fee_owed park shows as
// the node recorded it.

/** One invoice's state block: the served status, the fee_owed
 *  holding line when the status is fee_owed, the confirmed line
 *  when the node confirmed it, and the node's own
 *  confirmation-state sentence in every case. */
export function InvoiceState({ invoice }: { invoice: FiatInvoice }) {
  const t = text.fiatRails.upi;
  return (
    <>
      <p className="text-sm text-muted">{fill(t.invoices.state, { status: invoice.status })}</p>
      {invoice.status === 'fee_owed' ? <p className="text-sm font-bold text-danger">{t.invoiceState.feeOwed}</p> : null}
      {invoice.status === 'operator_confirmed' ? <p className="text-sm text-muted">{t.invoiceState.confirmed}</p> : null}
      <p className="text-sm text-muted">{fill(t.invoiceState.confirmationState, { state: invoice.confirmationState })}</p>
    </>
  );
}

/** The accounts list's row lines for one account: its identity
 *  line and its served verification state. */
function accountRowLabel(account: FiatRailAccount): string {
  return fill(text.fiatRails.upi.accounts.line, { vpa: account.vpa, payeeName: account.payeeName });
}

function accountRowRight(account: FiatRailAccount): string {
  return fill(text.fiatRails.upi.accounts.state, { status: account.verificationStatus });
}

/** The invoices list's row label for one invoice: its reference,
 *  its amount exactly as served (minor units) and its currency. */
function invoiceRowLabel(invoice: FiatInvoice): string {
  return fill(text.fiatRails.upi.invoices.line, {
    externalRef: invoice.externalRef,
    amount: String(invoice.amountFiatMinor),
    currency: invoice.currency,
  });
}

/** One labelled text input of the UPI forms: the FormField +
 *  Input pairing the register and create forms share, composed
 *  once here. The field is the central text module's own
 *  label/placeholder pair for the input. */
function TextField({
  field,
  value,
  onChange,
}: {
  field: { label: string; placeholder?: string };
  value: string;
  onChange: (value: string) => void;
}) {
  return (
    <FormField label={field.label}>
      <Input
        aria-label={field.label}
        placeholder={field.placeholder}
        value={value}
        onChange={(e) => onChange(e.target.value)}
      />
    </FormField>
  );
}

type RowListSectionProps<T extends { id: string }> = Omit<
  ListSectionProps,
  'children' | 'status' | 'errorMessage' | 'isEmpty'
> & {
  query: { isLoading: boolean; isError: boolean; error: { message: string } | null };
  items: T[];
  search?: ReturnType<typeof useMerchantSearch>;
  searchKind?: SearchKind;
  label: (item: T) => string;
  right: (item: T) => string;
  children: (item: T) => ReactNode;
};

/** One titled list whose rows are RowShells over a served item
 *  list — the accounts and the invoices lists share this frame too:
 *  the section head and read state from ListSection (the read state
 *  derived from the list's own query: its status, its error message
 *  and whether it served no items), one shell per item carrying
 *  the caller's label and right-hand line for that item, and the
 *  caller's per-item content under the row. */
function RowListSection<T extends { id: string }>({
  items,
  search,
  searchKind,
  label,
  right,
  children,
  query,
  ...list
}: RowListSectionProps<T>) {
  const visibleItems =
    search && searchKind ? filterBySearch(items, search, searchKind) : items;
  const emptyMessage = search
    ? merchantSearchEmptyMessage(search, list.emptyMessage)
    : list.emptyMessage;
  return (
    <ListSection
      {...list}
      status={readStatus(query)}
      errorMessage={query.error?.message}
      isEmpty={visibleItems.length === 0}
      emptyMessage={emptyMessage}
    >
      {search ? <MerchantSearchField search={search} /> : null}
      {visibleItems.map((item) => (
        <RowShell key={item.id} label={label(item)} right={right(item)}>
          {children(item)}
        </RowShell>
      ))}
    </ListSection>
  );
}

type ListSectionProps = {
  title: string;
  status: 'loading' | 'error' | 'ready';
  errorMessage?: string;
  isEmpty: boolean;
  emptyMessage: string;
  children: ReactNode;
};

/** One titled list with its read state — the accounts and the
 *  invoices lists share this exact frame. */
function ListSection({ title, status, errorMessage, isEmpty, emptyMessage, children }: ListSectionProps) {
  return (
    <>
      <h3>{title}</h3>
      <SectionState
        status={status}
        errorMessage={errorMessage}
        isEmpty={isEmpty}
        emptyMessage={emptyMessage}
        loadFailedText={text.fiatRails.loadFailed}
      />
      {children}
    </>
  );
}

export function UpiSection() {
  const t = text.fiatRails.upi;
  // The scope pick rides the shared project picker gate: its
  // explicit empty first option is this rail's operator scope,
  // the unpicked state.
  const activeProjects = useActiveProjects();
  const [selectedProject, setProjectId] = useState('');
  const projectId = selectedProject || undefined;
  const accountsQ = useFiatRailAccounts(projectId);
  const invoicesQ = useFiatInvoices(projectId);
  const invoiceSearch = useMerchantSearch(pageById('fiat-rails').permission, projectId);
  const action = useFiatUpiAction();
  const [msg, setMsg] = useState('');
  const [lastKind, setLastKind] = useState('');
  const [selectedInvoice, setSelectedInvoice] = useState('');
  const detailQ = useFiatInvoice(projectId, selectedInvoice || undefined);

  // The two forms' field values, one record per form with a
  // per-field setter, instead of one state hook per field.
  const [accountForm, setAccountForm] = useState({ vpa: '', payeeName: '' });
  const [invoiceForm, setInvoiceForm] = useState({ accountPick: '', externalRef: '', amountFiat: '', amountUsd: '' });
  const setAccountValue = (field: 'vpa' | 'payeeName', value: string) =>
    setAccountForm((prev) => ({ ...prev, [field]: value }));
  const setInvoiceValue = (field: 'accountPick' | 'externalRef' | 'amountFiat' | 'amountUsd', value: string) =>
    setInvoiceForm((prev) => ({ ...prev, [field]: value }));

  const accounts = accountsQ.data?.railAccounts ?? [];
  const invoices = invoicesQ.data?.invoices ?? [];
  const verifiedAccounts = accounts.filter((account) => account.verificationStatus === 'verified');

  const run = (call: Parameters<typeof action.mutate>[0]) => {
    setLastKind(call.kind);
    action.mutate(call, {
      onSuccess: () => setMsg(text.fiatRails.saved),
      onError: (err) => setMsg(err.message),
    });
  };

  const onRegister = (event: SubmitEvent) => {
    event.preventDefault();
    run({ kind: 'create-account', projectId, body: { rail: 'upi', vpa: accountForm.vpa, payeeName: accountForm.payeeName } });
  };

  const onCreateInvoice = (event: SubmitEvent) => {
    event.preventDefault();
    const fiatMinor = Number(invoiceForm.amountFiat);
    const usdMicros = Number(invoiceForm.amountUsd);
    if (!Number.isInteger(fiatMinor) || !Number.isInteger(usdMicros)) {
      setMsg(t.create.badAmount);
      return;
    }
    run({
      kind: 'create-invoice',
      projectId,
      body: {
        railAccountId: invoiceForm.accountPick,
        externalRef: invoiceForm.externalRef,
        amountFiatMinor: fiatMinor,
        amountUsdMicros: usdMicros,
      },
    });
  };

  return (
    <Panel title={t.panelTitle} sub={t.panelSub}>
      <ProjectPickerGate
        {...activeProjects}
        value={selectedProject}
        onChange={setProjectId}
        label={t.projectLabel}
        emptyLabel={t.noProjectOption}
      />

      <RowListSection
        title={t.accounts.title}
        query={accountsQ}
        emptyMessage={t.accounts.empty}
        items={accounts}
        label={accountRowLabel}
        right={accountRowRight}
      >
        {(account) =>
          account.verificationStatus !== 'verified' ? (
            <Button type="button" onClick={() => run({ kind: 'attest-account', projectId, accountId: account.id })}>
              {t.attest}
            </Button>
          ) : null
        }
      </RowListSection>

      <h3>{t.registerTitle}</h3>
      <form onSubmit={onRegister}>
        {[
          { field: t.vpa, value: accountForm.vpa, onChange: (value: string) => setAccountValue('vpa', value) },
          { field: t.payeeName, value: accountForm.payeeName, onChange: (value: string) => setAccountValue('payeeName', value) },
        ].map((cell) => (
          <TextField key={cell.field.label} field={cell.field} value={cell.value} onChange={cell.onChange} />
        ))}
        <MutationButton
          type="submit"
        mutation={{ isPending: action.isPending && lastKind === 'create-account', isSuccess: action.isSuccess && lastKind === 'create-account' }}
        labels={t.registerAction}>
          {t.registerSubmit}
        </MutationButton>
      </form>

      <RowListSection
        title={t.invoices.title}
        query={invoicesQ}
        emptyMessage={t.invoices.empty}
        items={invoices}
        search={invoiceSearch}
        searchKind="payment"
        label={invoiceRowLabel}
        right={(invoice) => invoice.txnRef}
      >
        {(invoice) => (
          <>
            <InvoiceState invoice={invoice} />
            <Button type="button" onClick={() => setSelectedInvoice(invoice.id)}>
              {t.detail.view}
            </Button>{' '}
            <Button
              type="button"
              onClick={() => run({ kind: 'confirm-invoice', projectId, invoiceId: invoice.id })}
            >
              {t.confirm}
            </Button>{' '}
            <Button type="button" onClick={() => run({ kind: 'cancel-invoice', projectId, invoiceId: invoice.id })}>
              {t.cancel}
            </Button>
          </>
        )}
      </RowListSection>

      {selectedInvoice ? (
        <>
          <h3>{t.detail.title}</h3>
          <ReadState
            status={readStatus(detailQ)}
            loadingText={text.common.loading}
            loadFailedText={text.fiatRails.loadFailed}
            errorMessage={detailQ.error?.message}
          />
          {detailQ.data ? <InvoiceState invoice={detailQ.data} /> : null}
        </>
      ) : null}

      <h3>{t.create.title}</h3>
      {verifiedAccounts.length === 0 ? (
        <p className="text-sm text-muted">{t.create.needAccount}</p>
      ) : (
        <form onSubmit={onCreateInvoice}>
          <FormField label={t.create.accountPick}>
            <Select
              aria-label={t.create.accountPick}
              value={invoiceForm.accountPick}
              onChange={(e) => setInvoiceValue('accountPick', e.target.value)}
            >
              <option value="">{t.create.accountPickEmpty}</option>
              {verifiedAccounts.map((account) => (
                <option key={account.id} value={account.id}>
                  {account.vpa}
                </option>
              ))}
            </Select>
          </FormField>
          <TextField
            field={t.create.externalRef}
            value={invoiceForm.externalRef}
            onChange={(value) => setInvoiceValue('externalRef', value)}
          />
          <TextField
            field={t.create.amountFiat}
            value={invoiceForm.amountFiat}
            onChange={(value) => setInvoiceValue('amountFiat', value)}
          />
          <TextField
            field={t.create.amountUsd}
            value={invoiceForm.amountUsd}
            onChange={(value) => setInvoiceValue('amountUsd', value)}
          />
          <MutationButton
            type="submit"
          mutation={{ isPending: action.isPending && lastKind === 'create-invoice', isSuccess: action.isSuccess && lastKind === 'create-invoice' }}
          labels={t.create.submitAction}>
            {t.create.submit}
          </MutationButton>
        </form>
      )}
      {msg ? <p className="text-sm">{msg}</p> : null}
    </Panel>
  );
}
