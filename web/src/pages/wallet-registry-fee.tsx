import type { ReactNode } from 'react';
import { LedgerRow } from '../components/ui/ledger-row';
import { Panel } from '../components/ui/panel';
import { fill, text } from '../config/text';
import { useFeePulls, useRegistryAudit } from '../lib/api/hooks';
import { SectionState, readStatus, unixTime } from './wallet-registry-shared';

// The fee half of the Wallet registry screen (story N4), split
// out of wallet-registry-page.tsx in the cloud-secrets-table
// pattern: the fee state (the pulls the registry recorded) and the
// registry audit, both rendered through the one record panel.

interface RecordSectionText {
  panelTitle: string;
  panelSub: string;
  empty: string;
}

interface RecordQuery {
  isLoading: boolean;
  isError: boolean;
  error: { message: string } | null;
  data: unknown;
}

// One served-record panel: the shared panel shell plus the read
// state of the query that serves it, so the fee state and the
// registry audit render through exactly one shape.
function RecordPanel({
  section,
  query,
  count,
  rows,
}: {
  section: RecordSectionText;
  query: RecordQuery;
  count: number;
  rows: ReactNode;
}) {
  return (
    <Panel title={section.panelTitle} sub={section.panelSub}>
      <SectionState
        status={readStatus(query)}
        errorMessage={query.error?.message}
        isEmpty={count === 0}
        emptyMessage={section.empty}
      />
      {rows}
    </Panel>
  );
}

// The fee state: the pulls the registry recorded, each with its
// settlement state exactly as served — a pull carries a settlement
// only when a confirmed fee sweep collected it, so a pull without
// one is shown as accrued and owed, never as settled.
export function FeeState() {
  const t = text.walletRegistry.fee;
  const pullsQ = useFeePulls();
  const pulls = pullsQ.data?.feePulls ?? [];
  return (
    <RecordPanel
      section={t}
      query={pullsQ}
      count={pulls.length}
      rows={pulls.map((pull) => (
        <div key={pull.seq} className="border-b border-line py-3 last:border-b-0">
          <LedgerRow label={fill(t.pull.line, { seq: String(pull.seq), walletId: pull.walletId, payerParty: pull.payerParty, source: pull.source })}>
            {fill(t.pull.amount, { amount: String(pull.amountMinor) })}
          </LedgerRow>
          {pull.merchantId ? <p className="text-sm text-muted">{fill(t.pull.merchant, { merchantId: pull.merchantId })}</p> : null}
          {pull.invoiceId ? <p className="text-sm text-muted">{fill(t.pull.invoice, { invoiceId: pull.invoiceId })}</p> : null}
          {pull.fx ? (
            <p className="text-sm text-muted">
              {fill(t.pull.fx, { rate: pull.fx.rate, provider: pull.fx.provider, rateDate: pull.fx.rateDate })}
            </p>
          ) : null}
          <p className="text-sm text-muted">
            {pull.settlement
              ? fill(t.pull.settled, { sweepTxRef: pull.settlement.sweepTxRef, when: unixTime(pull.settlement.settledAt) })
              : t.pull.unsettled}
          </p>
          <p className="text-sm text-muted">{fill(t.pull.at, { when: unixTime(pull.at) })}</p>
        </div>
      ))}
    />
  );
}

export function RegistryAudit() {
  const t = text.walletRegistry.audit;
  const auditQ = useRegistryAudit();
  const entries = auditQ.data?.audit ?? [];
  const rows = entries.map((entry) => (
    <LedgerRow
      key={entry.seq}
      label={fill(t.line, { action: entry.action, walletId: entry.walletId, actor: entry.actor })}
      sub={entry.detail}
    >
      {fill(t.at, { when: unixTime(entry.at) })}
    </LedgerRow>
  ));
  return <RecordPanel section={t} query={auditQ} count={entries.length} rows={rows} />;
}
