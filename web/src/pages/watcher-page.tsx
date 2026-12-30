import { StatusBadge } from '../components/ui/badge';
import { EmptyState } from '../components/ui/empty-state';
import { LedgerRow } from '../components/ui/ledger-row';
import { Panel } from '../components/ui/panel';
import { chainName } from '../config/chains';
import { pageById } from '../config/nav';
import { fill, text } from '../config/text';
import { ListPage } from '../layouts/list-page';
import { ApiError } from '../lib/api/client';
import { useWatcherStatus } from '../lib/api/hooks';
import type { WatcherChain } from '../lib/api/types';

// Watcher (packet F2): the retired pageWatcher() — one ledger row
// per network: the plain-English state line (connection, last block,
// confirmations, last problem, chain-identity proof) built exactly
// as the retired code built it, and a Live badge only when the
// network is configured, error-free and identity-checked; anything
// else stays Waiting.
function chainSub(c: WatcherChain): string {
  const t = text.money.watcher;
  if (!c.rpcConfigured) return t.notConfigured;
  return (
    fill(t.lastBlock, { block: c.lastProcessedBlock, count: c.confirmationsRequired }) +
    (c.lastError ? fill(t.lastProblem, { error: c.lastError }) : '') +
    (c.integrityVerified
      ? t.integrityOk
      : t.integrityUnknown +
        (c.integrityError ? fill(t.integrityErrorSuffix, { error: c.integrityError }) : t.integrityEnd))
  );
}

export function WatcherPage() {
  const page = pageById('watcher');
  const t = text.money.watcher;
  const watcherQ = useWatcherStatus();
  const chains = watcherQ.data?.chains ?? [];

  return (
    <ListPage title={page.title} sub={page.sub}>
      <Panel title={t.panelTitle} sub={t.panelSub}>
        {watcherQ.isLoading ? (
          <p className="text-muted">{t.loading}</p>
        ) : watcherQ.isError ? (
          <p role="alert" className="font-bold text-danger">
            {watcherQ.error instanceof ApiError && watcherQ.error.status === 404
              ? text.money.loadError.switchedOff
              : fill(text.money.loadError.failed, { message: watcherQ.error.message })}
          </p>
        ) : chains.length === 0 ? (
          <EmptyState message={t.empty} />
        ) : (
          <div>
            {chains.map((c) => {
              const healthy = c.rpcConfigured && !c.lastError && c.integrityVerified;
              return (
                <LedgerRow key={c.chainId} label={chainName(c.chainId)} sub={chainSub(c)}>
                  <StatusBadge status={healthy ? 'live' : 'pending'} />
                </LedgerRow>
              );
            })}
          </div>
        )}
      </Panel>
    </ListPage>
  );
}
