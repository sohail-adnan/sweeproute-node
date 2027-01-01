import { useState, type FormEvent } from 'react';
import { AmountDisplay } from '../components/ui/amount-display';
import { PageHead } from '../components/ui/page-head';
import { Button, EmptyState, LedgerRow, Panel, QueryHandoff, TextInputField } from '../components/ui';
import { fill, text } from '../config/text';
import { useAuditLog, useAuditSearch } from '../lib/api/hooks';
import type { AuditLogEntry } from '../lib/api/types';

type CloudAuditText = typeof text.cloudAudit;

// Audit log (story C5). The list binds the deployed cloud Worker's
// GET /admin/audit-log: fee-policy changes, newest first, paged by
// the Worker's own cursor (Previous returns to the page before,
// Next follows the answered nextCursor; there is no other filter
// because the route supports none). Each row expands to every
// remaining served field — collector, recipient, the before-and-
// after fee terms and the reason; the route serves no detail
// endpoint, so the expansion renders the row's own fields, never a
// second read, and a null old value (the first recorded change of
// a policy) shows as not set before. The search box binds the U3
// cloud search port's route shape, GET /admin/search?q=…, which
// searches the detail text of the whole audit log on the cloud —
// never the rows already on screen. That route is not yet in the
// deployed Worker surface, so until it lands a search surfaces the
// cloud's own error in the search panel and shows no results; the
// page says so plainly, and the list below keeps working in full.
// Both reads go through the shared cloud API client, which attaches
// the in-memory admin token the cloud session holds; a refused
// token ends the session through that one client, as on every
// cloud screen.
export function CloudAuditPage() {
  const t = text.cloudAudit;
  const [cursors, setCursors] = useState<Array<string | null>>([null]);
  const cursor = cursors[cursors.length - 1];
  const listQ = useAuditLog(cursor, t.pageLimit);
  const entries = listQ.data?.auditLogs ?? [];

  const [openId, setOpenId] = useState<number | null>(null);
  const [searchInput, setSearchInput] = useState('');
  const [searchQuery, setSearchQuery] = useState('');
  const searchQ = useAuditSearch(searchQuery);
  const hits = searchQ.data?.results ?? [];

  const onSearch = (event: FormEvent) => {
    event.preventDefault();
    setSearchQuery(searchInput.trim());
  };

  const onClearSearch = () => {
    setSearchInput('');
    setSearchQuery('');
  };

  return (
    <>
      <PageHead title={t.title} sub={t.sub} />
      <Panel title={t.search.title} sub={t.search.sub}>
        <form onSubmit={onSearch}>
          <TextInputField
            label={t.search.label}
            placeholder={t.search.placeholder}
            value={searchInput}
            maxLength={t.search.maxQueryChars}
            onChange={(event) => setSearchInput(event.target.value)}
          />
          <Button type="submit" variant="primary">
            {t.search.button}
          </Button>
          {searchQuery ? (
            <Button type="button" onClick={onClearSearch}>
              {t.search.clear}
            </Button>
          ) : null}
        </form>
        {searchQuery ? (
          <div className="mt-3">
            <QueryHandoff query={searchQ} loadFailedText={t.search.loadFailed} loadingLabel={t.search.loading} rows={2}>
              {hits.length === 0 && searchQ.isSuccess ? (
                <EmptyState message={t.search.empty} />
              ) : (
                <div>
                  {hits.map((hit) => (
                    <LedgerRow
                      key={hit.seq}
                      label={hit.action}
                      sub={fill(t.search.hitLine, { seq: hit.seq }) + ' · ' + hit.actor}
                    >
                      <span className="text-sm">{hit.detail}</span>
                    </LedgerRow>
                  ))}
                </div>
              )}
            </QueryHandoff>
            <p className="mt-3 text-sm text-muted">{t.search.notDeployed}</p>
          </div>
        ) : null}
      </Panel>
      <Panel title={t.title}>
        <QueryHandoff query={listQ} loadFailedText={t.loadFailed} loadingLabel={t.loading} rows={3}>
          {entries.length === 0 && listQ.isSuccess ? (
            <EmptyState message={t.empty} />
          ) : (
            <div>
              {entries.map((entry) => (
                <AuditRow key={entry.id} t={t} entry={entry} open={openId === entry.id} onToggle={() => setOpenId(openId === entry.id ? null : entry.id)} />
              ))}
            </div>
          )}
        </QueryHandoff>
        <div className="mt-3 flex gap-2">
          <Button disabled={cursors.length <= 1} onClick={() => setCursors((prev) => prev.slice(0, -1))}>
            {t.paging.previous}
          </Button>
          <Button
            disabled={!listQ.data?.nextCursor}
            onClick={() => listQ.data?.nextCursor && setCursors((prev) => [...prev, listQ.data.nextCursor])}
          >
            {t.paging.next}
          </Button>
        </div>
      </Panel>
    </>
  );
}

function bps(t: CloudAuditText, value: number | null): string {
  return value === null ? t.detail.noPrior : fill(t.detail.bpsValue, { value });
}

function FlatValue({ t, value }: { t: CloudAuditText; value: number | null }) {
  if (value === null) return <>{t.detail.noPrior}</>;
  return <AmountDisplay raw={String(value)} decimals={t.detail.flatDecimals} symbol="USD" />;
}

function AuditRow({
  t,
  entry,
  open,
  onToggle,
}: {
  t: CloudAuditText;
  entry: AuditLogEntry;
  open: boolean;
  onToggle: () => void;
}) {
  return (
    <div>
      <LedgerRow label={entry.actor} sub={fill(t.chainLine, { chainId: entry.chainId }) + ' · ' + entry.createdAt}>
        <div className="text-sm text-muted">
          {t.flatLine} <AmountDisplay raw={String(entry.newFlatUsdMicros)} decimals={t.detail.flatDecimals} symbol="USD" />
        </div>
        <Button onClick={onToggle}>{open ? t.hideDetails : t.showDetails}</Button>
      </LedgerRow>
      {open ? (
        <div className="border-b border-line py-3">
          <LedgerRow label={t.detail.collector}>
            <span className="text-sm">{entry.operatorCollector}</span>
          </LedgerRow>
          <LedgerRow label={t.detail.recipient}>
            <span className="text-sm">{entry.recipient}</span>
          </LedgerRow>
          <LedgerRow label={t.detail.flat}>
            <span className="text-sm">
              <FlatValue t={t} value={entry.oldFlatUsdMicros} /> → <FlatValue t={t} value={entry.newFlatUsdMicros} />
            </span>
          </LedgerRow>
          <LedgerRow label={t.detail.platformBps}>
            <span className="text-sm">
              {fill(t.detail.changeLine, { before: bps(t, entry.oldPlatformBps), after: bps(t, entry.newPlatformBps) })}
            </span>
          </LedgerRow>
          <LedgerRow label={t.detail.operatorBps}>
            <span className="text-sm">
              {fill(t.detail.changeLine, { before: bps(t, entry.oldOperatorBps), after: bps(t, entry.newOperatorBps) })}
            </span>
          </LedgerRow>
          <LedgerRow label={t.detail.reason}>
            <span className="text-sm">{entry.reason ?? t.detail.noReason}</span>
          </LedgerRow>
        </div>
      ) : null}
    </div>
  );
}
