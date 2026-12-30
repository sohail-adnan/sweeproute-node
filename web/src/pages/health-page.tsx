import { StatusBadge } from '../components/ui/badge';
import { LedgerRow } from '../components/ui/ledger-row';
import { Panel } from '../components/ui/panel';
import { chainName } from '../config/chains';
import { pageById } from '../config/nav';
import { fill, text } from '../config/text';
import { ListPage } from '../layouts/list-page';
import { ApiError } from '../lib/api/client';
import { useHealth } from '../lib/api/hooks';

// Health (packet F4): the retired pageHealth() — three ledger rows
// in plain words: the database state with its Live/Failed badge, the
// custody line, and the networks set up on this node, by name. The
// read is the shared health hook (the same /health probe the shell
// pills use, on its 30-second refresh). The retired page also poked
// the shell pills after loading; the framework shell owns its pills
// through its own hooks, so there is nothing to poke here.
export function HealthPage() {
  const page = pageById('health');
  const t = text.overviewPages.health;
  const healthQ = useHealth();
  const h = healthQ.data;

  return (
    <ListPage title={page.title} sub={page.sub}>
      <Panel title={t.panelTitle} sub={t.panelSub}>
        {healthQ.isLoading ? (
          <p className="text-muted">{t.loading}</p>
        ) : healthQ.isError ? (
          <p role="alert" className="font-bold text-danger">
            {healthQ.error instanceof ApiError && healthQ.error.status === 404
              ? text.money.loadError.switchedOff
              : fill(text.money.loadError.failed, { message: healthQ.error.message })}
          </p>
        ) : h ? (
          <div>
            <LedgerRow label={t.database} sub={h.postgres ? t.databaseOk : t.databaseBad}>
              <StatusBadge status={h.postgres ? 'live' : 'failed'} />
            </LedgerRow>
            <LedgerRow label={t.custody} sub={t.custodySub} />
            <LedgerRow
              label={t.networks}
              sub={
                h.chains && h.chains.length
                  ? h.chains.map((id) => chainName(id)).join(', ')
                  : t.noNetworks
              }
            />
          </div>
        ) : null}
      </Panel>
    </ListPage>
  );
}
