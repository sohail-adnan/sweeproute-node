import { SplitRail, Button, FormField, Input, Select, PageHead, Panel } from '../components/ui';
import { useState } from 'react';
import { Link } from 'react-router-dom';
import { PageQueryError } from '../components/ui/page-query-state';
import { CHAIN_META, CHAIN_ORDER, chainOptionLabel } from '../config/chains';
import { pageById } from '../config/nav';
import { fill, text } from '../config/text';
import { FormPage, FormPageBackLink } from '../layouts/form-page';
import { useCreatePayment, useProjects } from '../lib/api/hooks';
import type { CreatePaymentResponse } from '../lib/api/types';
import { dollarsToUnits, formatTokenUnits } from '../lib/utils';

// Create invoice (packet F2): the retired pageCreateInvoice() and
// its index.html template form, field for field — merchant project,
// network, order number, and the two amount boxes. The dollar box
// and the smallest-units box are kept in step in both directions,
// and the submit sends the visible smallest-units value only when
// the two boxes agree exactly; it never silently sends a different
// amount. Success shows the deposit address, the split rail and the
// checkout link, as the retired message block did.
const DIGITS = /^\d+$/;

import { PageHeadLoading } from '../components/ui/page-query-state';
export function CreateInvoicePage() {
  const page = pageById('create-invoice');
  const projectsQ = useProjects();
  const createPayment = useCreatePayment();
  const t = text.money.createInvoice;

  const [projectId, setProjectId] = useState('');
  const [chainId, setChainId] = useState<number>(CHAIN_ORDER[0]);
  const [orderId, setOrderId] = useState('');
  const [amountDollars, setAmountDollars] = useState('');
  const [baseAmount, setBaseAmount] = useState('');
  const [error, setError] = useState('');
  const [result, setResult] = useState<CreatePaymentResponse | null>(null);

  if (projectsQ.isLoading) {
    return (
      <>
        <FormPageBackLink to={pageById('invoices').path} label={t.backToInvoices} />
        <PageHeadLoading page={page} label={text.common.loading} />
      </>
    );
  }

  if (projectsQ.isError) {
    return (
      <>
        <FormPageBackLink to={pageById('invoices').path} label={t.backToInvoices} />
        <PageHead title={page.title} sub={page.sub} />
        <PageQueryError onRetry={() => void projectsQ.refetch()} />
      </>
    );
  }

  const projects = projectsQ.data?.projects ?? [];
  const activeProjects = projects.filter((p) => !p.disabledAt);
  // The retired select showed its first option until the operator
  // chose; the controlled select keeps the same effective value.
  const selectedProject = projectId || activeProjects[0]?.id || '';

  const syncFromDollars = (dollars: string, chain: number) => {
    const meta = CHAIN_META[chain];
    const units = meta ? dollarsToUnits(dollars, meta.decimals) : null;
    setBaseAmount(units === null ? '' : units);
  };
  const syncFromBaseAmount = (units: string, chain: number) => {
    const meta = CHAIN_META[chain];
    if (!meta || !DIGITS.test(units)) {
      setAmountDollars('');
      return;
    }
    const dollars = formatTokenUnits(units, meta.decimals);
    setAmountDollars(dollars === 'Unavailable' ? '' : dollars);
  };

  const onSubmit = () => {
    setError('');
    setResult(null);
    if (!selectedProject) {
      setError(t.noProjectError);
      return;
    }
    const meta = CHAIN_META[chainId];
    if (!meta) {
      setError(t.noNetworkError);
      return;
    }
    // Submit the visible baseAmount exactly, and refuse if the
    // dollar box no longer matches it (the retired rule, verbatim).
    const units = dollarsToUnits(amountDollars, meta.decimals);
    if (
      !DIGITS.test(baseAmount) ||
      BigInt(baseAmount) <= 0n ||
      units === null ||
      BigInt(units) !== BigInt(baseAmount)
    ) {
      setError(t.amountError);
      return;
    }
    createPayment.mutate(
      { projectId: selectedProject, chainId, orderId, baseAmount },
      {
        onSuccess: (res) => {
          setResult(res);
        },
        onError: (err) => {
          setError(err.message);
        },
      },
    );
  };

  return (
    <>
      <FormPageBackLink to={pageById('invoices').path} label={t.backToInvoices} />
      <FormPage title={page.title} sub={page.sub} submitLabel={t.submit} error={error} onSubmit={onSubmit} mutation={createPayment} labels={t.submitAction}>
        <p className="mb-2 text-muted">{t.panelSub}</p>
        <FormField label={t.projectLabel}>
          <Select
            name="projectId"
            required
            value={selectedProject}
            onChange={(e) => setProjectId(e.target.value)}
          >
            {activeProjects.length === 0 ? (
              <option value="">{t.noProjectOption}</option>
            ) : (
              activeProjects.map((p) => (
                <option key={p.id} value={p.id}>
                  {p.name}
                </option>
              ))
            )}
          </Select>
        </FormField>
        <FormField label={t.networkLabel}>
          <Select
            name="chainId"
            required
            value={chainId}
            onChange={(e) => {
              const next = Number(e.target.value);
              setChainId(next);
              syncFromDollars(amountDollars, next);
            }}
          >
            {CHAIN_ORDER.map((id) => (
              <option key={id} value={id}>
                {chainOptionLabel(id)}
              </option>
            ))}
          </Select>
        </FormField>
        <FormField label={t.orderLabel}>
          <Input
            name="orderId"
            required
            placeholder={t.orderPlaceholder}
            value={orderId}
            onChange={(e) => setOrderId(e.target.value)}
          />
        </FormField>
        <FormField label={t.dollarsLabel}>
          <Input
            name="amountDollars"
            required
            inputMode="decimal"
            placeholder={t.dollarsPlaceholder}
            value={amountDollars}
            onChange={(e) => {
              setAmountDollars(e.target.value);
              syncFromDollars(e.target.value, chainId);
            }}
          />
        </FormField>
        <FormField label={t.unitsLabel}>
          <Input
            name="baseAmount"
            required
            inputMode="numeric"
            pattern="[0-9]+"
            placeholder={t.unitsPlaceholder}
            value={baseAmount}
            onChange={(e) => {
              setBaseAmount(e.target.value);
              syncFromBaseAmount(e.target.value, chainId);
            }}
          />
        </FormField>
        <p className="text-sm text-muted">{t.note}</p>
      </FormPage>

      {result ? (
        <Panel>
          <p>{fill(t.created, { address: result.payment.depositAddress ?? '' })}</p>
          <SplitRail payment={result.payment} />
          <div className="mt-3 flex flex-wrap gap-2">
            <Button asChild variant="primary">
              <Link to={'/checkout/' + encodeURIComponent(result.payment.id)}>{t.openCheckout}</Link>
            </Button>
          </div>
        </Panel>
      ) : null}
    </>
  );
}
