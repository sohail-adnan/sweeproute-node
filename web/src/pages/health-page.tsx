import { StatusLedgerRows } from '../components/ui';
import { chainName } from '../config/chains';
import { pageById } from '../config/nav';
import { text } from '../config/text';
import { QueryPanelPage } from '../layouts/query-panel-page';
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
  const networksSub =
    h?.chains && h.chains.length ? h.chains.map((id) => chainName(id)).join(', ') : t.noNetworks;

  return (
    <QueryPanelPage page={page} panel={t} query={healthQ}>
      {h ? (
        <StatusLedgerRows
          rows={[
            {
              label: t.database,
              sub: h.postgres ? t.databaseOk : t.databaseBad,
              status: h.postgres ? 'live' : 'failed',
            },
            { label: t.custody, sub: t.custodySub },
            { label: t.networks, sub: networksSub },
          ]}
        />
      ) : null}
    </QueryPanelPage>
  );
}
