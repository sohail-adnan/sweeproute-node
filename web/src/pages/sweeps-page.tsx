import { useState, type FormEvent } from 'react';
import { StatusBadge } from '../components/ui/badge';
import { Button } from '../components/ui/button';
import { EmptyState } from '../components/ui/empty-state';
import { FormField, Input, Select } from '../components/ui/form-field';
import { Panel } from '../components/ui/panel';
import { CHAIN_ORDER, chainName, chainOptionLabel } from '../config/chains';
import { pageById } from '../config/nav';
import { fill, text } from '../config/text';
import { ListPage } from '../layouts/list-page';
import { ApiError } from '../lib/api/client';
import {
  useMarkSweepConfirmed,
  useMarkSweepSubmitted,
  useRequeueSweep,
  useSweeps,
  useTriggerSweep,
} from '../lib/api/hooks';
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
export function SweepsPage() {
  const page = pageById('sweeps');
  const t = text.money.sweeps;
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
          <Button variant="primary" size="sm" onClick={() => onMarkConfirmed(batch)}>
            {t.markConfirmed}
          </Button>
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
        <form onSubmit={(e) => onMarkSubmitted(e, batch)} className="mt-2">
          <FormField label={t.txHashLabel}>
            <Input name="txHash" value={txHash} onChange={(e) => setTxHash(e.target.value)} />
          </FormField>
          <Button variant="primary" size="sm" type="submit">
            {t.markSubmitted}
          </Button>
        </form>
      ) : null}
      {requeueFor === batch.id ? (
        <form onSubmit={(e) => onRequeue(e, batch)} className="mt-2">
          <FormField label={t.requeueReasonLabel}>
            <Input name="reason" value={reason} onChange={(e) => setReason(e.target.value)} />
          </FormField>
          <Button variant="primary" size="sm" type="submit">
            {t.requeue}
          </Button>
        </form>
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
          <Button variant="primary" type="submit">
            {t.queueSubmit}
          </Button>
        </form>
        <p className="mt-2 text-sm text-muted" role="status">
          {msg}
        </p>
      </Panel>

      <Panel title={t.batchesTitle}>
        {sweepsQ.isLoading ? (
          <p className="text-muted">{t.loadingBatches}</p>
        ) : sweepsQ.isError ? (
          <p role="alert" className="font-bold text-danger">
            {sweepsQ.error instanceof ApiError && sweepsQ.error.status === 404
              ? text.money.loadError.switchedOff
              : fill(text.money.loadError.failed, { message: sweepsQ.error.message })}
          </p>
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
