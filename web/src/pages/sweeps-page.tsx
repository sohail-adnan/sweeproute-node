import {
  useMarkSweepConfirmed,
  useMarkSweepSubmitted,
  useRequeueSweep,
  useSweeps,
  useTriggerSweep,
} from '../lib/api/hooks';
import { useState, type FormEvent } from 'react';
import { OptionalFeatureError } from '../components/ui/optional-feature-error';
import { StatusBadge } from '../components/ui/badge';
import { EmptyState } from '../components/ui/empty-state';
import { Button, MutationButton } from '../components/ui/button';
import { FormField, Input, Select } from '../components/ui/form-field';
import { Panel } from '../components/ui/panel';
import { CHAIN_ORDER, chainName, chainOptionLabel } from '../config/chains';
import { pageById } from '../config/nav';
import { fill, text } from '../config/text';
import { ListPage } from '../layouts/list-page';
import type { SweepBatch } from '../lib/api/types';

// Sweeps (packet F2): the retired pageSweeps() — the trigger form
// (network select + queue button), the one status line every action
// reports to, and the batch list with its lifecycle actions (copy
// sweep data, mark submitted, mark confirmed, requeue). The retired
// page collected the transaction hash and the failure reason with
// window.prompt; the framework collects them in inline forms under
// the batch, with the prompt's own wording as the field label — the
// routes, bodies and outcomes are unchanged. After a successful
// action the retired page re-rendered itself (fresh list, empty
// status line); the mutations invalidate the sweeps query and the
// page clears its status line the same way.
import { LoadingSkeleton } from '../components/ui/skeleton';
// One batch lifecycle inline form: the labelled input and the
// submit MutationButton the mark-submitted and requeue forms
// share; each call site keeps only its own field and mutation.
function BatchActionForm({
  fieldLabel,
  inputName,
  value,
  onChange,
  onSubmit,
  mutation,
  labels,
  submitLabel,
}: {
  fieldLabel: string;
  inputName: string;
  value: string;
  onChange: (value: string) => void;
  onSubmit: (event: FormEvent) => void;
  mutation: { isPending: boolean; isSuccess: boolean };
  labels: { pending: string; success: string };
  submitLabel: string;
}) {
  return (
    <form onSubmit={onSubmit} className="mt-2">
      <FormField label={fieldLabel}>
        <Input name={inputName} value={value} onChange={(e) => onChange(e.target.value)} />
      </FormField>
      <MutationButton variant="primary" size="sm" type="submit" mutation={mutation} labels={labels}>
        {submitLabel}
      </MutationButton>
    </form>
  );
}

export function SweepsPage() {
  const t = text.money.sweeps;
  const page = pageById('sweeps');
  const sweepsQ = useSweeps();
  const trigger = useTriggerSweep();
  const markSubmitted = useMarkSweepSubmitted();
  const markConfirmed = useMarkSweepConfirmed();
  const requeue = useRequeueSweep();

  const [chainId, setChainId] = useState<number>(CHAIN_ORDER[0]);
  const [msg, setMsg] = useState('');
  const [submitFor, setSubmitFor] = useState<string | null>(null);
  const [txHash, setTxHash] = useState('');
  const [requeueFor, setRequeueFor] = useState<string | null>(null);
  const [reason, setReason] = useState('');

  const onTrigger = (event: FormEvent) => {
    event.preventDefault();
    trigger.mutate(chainId, {
      onSuccess: (res) => {
        setMsg(res.queued ? t.queued : t.noneReady);
      },
      onError: (err) => {
        setMsg(err.message);
      },
    });
  };

  const copyData = async (batch: SweepBatch) => {
    try {
      await navigator.clipboard.writeText(batch.calldata ?? '');
      setMsg(fill(t.copied, { id: batch.id.slice(0, 8) }));
    } catch {
      // Clipboard unavailable: the retired handler left the status
      // line unchanged too (its promise rejected silently).
    }
  };

  const onMarkSubmitted = (event: FormEvent, batch: SweepBatch) => {
    event.preventDefault();
    markSubmitted.mutate(
      { id: batch.id, txHash: txHash.trim() },
      {
        onSuccess: () => {
          setSubmitFor(null);
          setTxHash('');
          setMsg('');
        },
        onError: (err) => {
          setMsg(err.message);
        },
      },
    );
  };

  const onMarkConfirmed = (batch: SweepBatch) => {
    markConfirmed.mutate(
      { id: batch.id, txHash: batch.txHash ?? '' },
      {
        onSuccess: () => {
          setMsg('');
        },
        onError: (err) => {
          setMsg(err.message);
        },
      },
    );
  };

  const onRequeue = (event: FormEvent, batch: SweepBatch) => {
    event.preventDefault();
    requeue.mutate(
      { id: batch.id, reason },
      {
        onSuccess: () => {
          setRequeueFor(null);
          setReason('');
          setMsg('');
        },
        onError: (err) => {
          setMsg(err.message);
        },
      },
    );
  };

  const batchActions = (batch: SweepBatch) => (
    <>
      <div className="mt-2 flex flex-wrap gap-2">
        {batch.calldata ? (
          <Button variant="ghost" size="sm" onClick={() => void copyData(batch)}>
            {t.copyData}
          </Button>
        ) : null}
        {batch.status === 'queued' || batch.status === 'pending_submission' ? (
          <Button
            variant="primary"
            size="sm"
            onClick={() => {
              setSubmitFor(submitFor === batch.id ? null : batch.id);
              setTxHash('');
            }}
          >
            {t.markSubmitted}
          </Button>
        ) : null}
        {batch.status === 'submitted' && batch.txHash ? (
          <MutationButton
            variant="primary"
            size="sm"
            onClick={() => onMarkConfirmed(batch)}
          mutation={markConfirmed}
          labels={t.actions.markConfirm}>
            {t.markConfirmed}
          </MutationButton>
        ) : null}
        {['queued', 'pending_submission', 'submitted', 'failed'].includes(batch.status) ? (
          <Button
            variant="ghost"
            size="sm"
            onClick={() => {
              setRequeueFor(requeueFor === batch.id ? null : batch.id);
              setReason(t.requeueDefaultReason);
            }}
          >
            {t.requeue}
          </Button>
        ) : null}
      </div>
      {submitFor === batch.id ? (
        <BatchActionForm
          fieldLabel={t.txHashLabel}
          inputName="txHash"
          value={txHash}
          onChange={setTxHash}
          onSubmit={(e) => onMarkSubmitted(e, batch)}
          mutation={markSubmitted}
          labels={t.actions.markSubmit}
          submitLabel={t.markSubmitted}
        />
      ) : null}
      {requeueFor === batch.id ? (
        <BatchActionForm
          submitLabel={t.requeue}
          labels={t.actions.requeue}
          mutation={requeue}
          onSubmit={(e) => onRequeue(e, batch)}
          onChange={setReason}
          value={reason}
          inputName="reason"
          fieldLabel={t.requeueReasonLabel}
        />
      ) : null}
    </>
  );

  return (
    <ListPage title={page.title} sub={page.sub}>
      <Panel title={page.title} sub={t.panelSub}>
        <form onSubmit={onTrigger} className="flex flex-wrap items-end gap-2">
          <Select
            name="chainId"
            aria-label={t.networkLabel}
            value={chainId}
            onChange={(e) => setChainId(Number(e.target.value))}
          >
            {CHAIN_ORDER.map((id) => (
              <option key={id} value={id}>
                {chainOptionLabel(id)}
              </option>
            ))}
          </Select>
          <MutationButton
            variant="primary"
            type="submit"
          mutation={trigger}
          labels={t.actions.queue}>
            {t.queueSubmit}
          </MutationButton>
        </form>
        <p className="mt-2 text-sm text-muted" role="status">
          {msg}
        </p>
      </Panel>

      <Panel title={t.batchesTitle}>
        {sweepsQ.isLoading ? (
          <LoadingSkeleton label={t.loadingBatches} rows={2} />
        ) : sweepsQ.isError ? (
          <OptionalFeatureError error={sweepsQ.error} />
        ) : (sweepsQ.data?.batches.length ?? 0) === 0 ? (
          <EmptyState message={t.emptyBatches} />
        ) : (
          <div>
            {sweepsQ.data?.batches.map((batch) => (
              <div
                key={batch.id}
                className="flex items-start justify-between gap-4 border-b border-line py-3 last:border-b-0"
              >
                <div className="min-w-0">
                  <div className="font-bold wrap-anywhere">
                    {fill(t.batchTitle, { id: batch.id.slice(0, 8), chain: chainName(batch.chainId) })}
                  </div>
                  <div className="text-sm text-muted wrap-anywhere">
                    {fill(t.batchSub, { count: batch.itemCount, total: batch.totalGross })}
                    {batch.txHash ? fill(t.batchTx, { txHash: batch.txHash }) : ''}
                  </div>
                  {batchActions(batch)}
                </div>
                <div className="flex-none">
                  <StatusBadge status={batch.status} />
                </div>
              </div>
            ))}
          </div>
        )}
      </Panel>
    </ListPage>
  );
}
