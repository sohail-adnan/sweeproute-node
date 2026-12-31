import { useState } from 'react';
import { AmountDisplay, SplitRail } from '../components/ui/amount-display';
import { Badge, StatusBadge, statusTone } from '../components/ui/badge';
import { Button } from '../components/ui/button';
import { Checklist } from '../components/ui/checklist';
import { ConfirmDialog } from '../components/ui/confirm-dialog';
import { DataTable, type DataColumn } from '../components/ui/data-table';
import { EmptyState } from '../components/ui/empty-state';
import { FieldSet, FormField, Input, Select, Textarea } from '../components/ui/form-field';
import { LedgerRow } from '../components/ui/ledger-row';
import { PageHead } from '../components/ui/page-head';
import { PaymentRow } from '../components/ui/payment-row';
import { Panel } from '../components/ui/panel';
import { StatCard } from '../components/ui/stat-card';
import { text } from '../config/text';
import type { Payment } from '../lib/api/types';

// The component catalogue (DESIGN rule 3): every standard part,
// rendered once with its variants, composed from the same library and
// the same central text module as the real pages. A part is not
// standard until it appears here, and the 4-cell visual proof runs
// against this page as well as the product pages.
interface SampleRow {
  id: string;
  name: string;
  status: string;
  raw: string;
}

const SAMPLE_ROWS: SampleRow[] = [
  { id: '1', name: text.catalogue.sampleRows.first, status: 'complete', raw: '10000000' },
  { id: '2', name: text.catalogue.sampleRows.second, status: 'pending', raw: '2500000' },
  { id: '3', name: text.catalogue.sampleRows.third, status: 'failed', raw: '500000' },
];

const SAMPLE_PAYMENT: Payment = {
  id: 'pay-1',
  projectId: 'p1',
  status: 'complete',
  expectedAmount: '10000000',
  receivedAmount: '10000000',
  depositAddress: '0x2222222222222222222222222222222222222222',
  netAmount: '8700000',
  operatorFee: '200000',
  platformFee: '1100000',
  tokenDecimals: 6,
  tokenSymbol: 'USDC',
  orderId: 'inv-1001',
  chainId: 84532,
};

export function CataloguePage() {
  const c = text.catalogue;
  const [dialogOpen, setDialogOpen] = useState(false);
  const [confirmed, setConfirmed] = useState(false);

  const columns: Array<DataColumn<SampleRow>> = [
    { key: 'name', header: c.tableColumns.name, render: (r) => r.name },
    {
      key: 'state',
      header: c.tableColumns.state,
      render: (r) => <Badge tone={statusTone(r.status)}>{r.status}</Badge>,
    },
    {
      key: 'amount',
      header: c.tableColumns.amount,
      align: 'right',
      render: (r) => <AmountDisplay raw={r.raw} decimals={6} symbol="USDC" />,
    },
  ];

  return (
    <>
      <PageHead title={c.title} sub={c.sub} />

      <Panel title={c.sections.buttons}>
        <div className="flex flex-wrap gap-2">
          <Button variant="primary">{c.buttonLabels.primary}</Button>
          <Button variant="outline">{c.buttonLabels.ghost}</Button>
          <Button variant="danger">{c.buttonLabels.danger}</Button>
          <Button size="sm" variant="ghost">
            {c.moreButtonLabels.small}
          </Button>
        </div>
      </Panel>

      <Panel title={c.sections.badges}>
        <div className="flex flex-wrap gap-2">
          <Badge tone="ok">{text.status.complete}</Badge>
          <Badge tone="pending">{text.status.pending}</Badge>
          <Badge tone="err">{text.status.failed}</Badge>
          <Badge tone="neutral">{text.status.planned}</Badge>
        </div>
      </Panel>

      <Panel title={c.sections.statCard}>
        <div className="flex flex-wrap gap-3">
          <StatCard value="42" label={text.overview.stats.projects} />
        </div>
      </Panel>

      <Panel title={c.moreSections.dataTable}>
        <DataTable columns={columns} rows={SAMPLE_ROWS} rowKey={(r) => r.id} />
      </Panel>

      <Panel title={c.moreSections.formFields}>
        <FieldSet legend={c.form.legend}>
          <FormField label={c.form.nameLabel} help={c.form.nameHelp}>
            <Input name="catalogue-name" autoComplete="off" />
          </FormField>
          <FormField label={c.form.modeLabel}>
            <Select name="catalogue-mode">
              <option value="hybrid">{c.form.modeOptions.hybrid}</option>
              <option value="operator">{c.form.modeOptions.operator}</option>
              <option value="merchant">{c.form.modeOptions.merchant}</option>
            </Select>
          </FormField>
          <FormField label={c.form.noteLabel} error={c.form.noteError}>
            <Textarea name="catalogue-note" rows={2} />
          </FormField>
        </FieldSet>
      </Panel>

      <Panel title={c.moreSections.emptyState}>
        <EmptyState message={c.empty.message} action={<Button variant="primary">{c.empty.action}</Button>} />
      </Panel>

      <Panel title={c.moreSections.confirmDialog}>
        <Button variant="outline" onClick={() => setDialogOpen(true)}>
          {c.confirm.open}
        </Button>
        {confirmed ? <p className="mt-3 text-muted">{c.moreConfirm.confirmed}</p> : null}
        <ConfirmDialog
          open={dialogOpen}
          onOpenChange={setDialogOpen}
          title={c.confirm.title}
          body={c.confirm.body}
          confirmLabel={c.confirm.confirmLabel}
          cancelLabel={c.moreConfirm.cancelLabel}
          danger
          onConfirm={() => setConfirmed(true)}
        />
      </Panel>

      <Panel title={c.moreSections.amounts}>
        <SplitRail payment={SAMPLE_PAYMENT} />
      </Panel>

      <Panel title={c.moreSections.paymentRow}>
        <PaymentRow payment={SAMPLE_PAYMENT} projectName={c.sampleRows.first} withSplit />
        <div className="mt-3 flex flex-wrap gap-2">
          <StatusBadge status="confirming" />
          <StatusBadge status="submission_unknown" />
          <StatusBadge status="swept" />
          <StatusBadge status="" />
        </div>
      </Panel>

      <Panel title={c.moreSections.checklist}>
        <Checklist
          doneLabel={text.common.done}
          toDoLabel={text.common.toDo}
          items={[
            { id: 'done', label: c.checklistSample.doneStep, hint: c.checklistSample.doneHint, done: true },
            {
              id: 'todo',
              label: c.checklistSample.todoStep,
              hint: c.checklistSample.todoHint,
              done: false,
              actionLabel: c.checklistSample.todoAction,
              onAction: () => undefined,
            },
          ]}
        />
      </Panel>

      <Panel title={c.moreSections.panels} sub={text.overview.thisNode.moneySafetyValue}>
        <LedgerRow label={c.ledger.rowLabel} sub={c.ledger.rowSub}>
          {c.ledger.rowValue}
        </LedgerRow>
      </Panel>
    </>
  );
}
