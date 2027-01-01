import { Badge } from '../components/ui/badge';
import { Button } from '../components/ui/button';
import { LedgerRow } from '../components/ui/ledger-row';
import { PageHead } from '../components/ui/page-head';
import { Panel } from '../components/ui/panel';
import { fill, text } from '../config/text';
import { cloudEdition } from '../editions/cloud';
import { Link } from 'react-router-dom';

// The cloud edition's home (story U0) links the active screens and
// lists this edition's remaining planned screens from the registry.
export function CloudHomePage() {
  const home = cloudEdition.routes.find((r) => r.id === 'cloud-overview');
  const planned = cloudEdition.routes.filter((r) => r.status === 'planned' && r.layout === 'shell');
  const active = cloudEdition.navGroups
    .flatMap((g) => g.pages)
    .filter((p) => p.status === 'active' && p.id !== 'cloud-overview');
  return (
    <>
      <PageHead title={home?.title ?? text.cloudConsole.title} sub={text.cloudConsole.sub} />
      <Panel title={text.cloudConsole.activeTitle} sub={text.cloudConsole.activeSub}>
        {active.map((p) => (
          <LedgerRow key={p.id} label={p.title}>
            <Button asChild size="sm">
              <Link to={p.path}>{p.label}</Link>
            </Button>
          </LedgerRow>
        ))}
      </Panel>
      <Panel title={text.cloudConsole.plannedTitle} sub={text.cloudConsole.plannedSub}>
        {planned.map((r) => (
          <LedgerRow key={r.id} label={r.title} sub={fill(text.cloudConsole.storyLine, { story: r.story })}>
            <Badge tone="pending">{text.status.planned}</Badge>
          </LedgerRow>
        ))}
      </Panel>
    </>
  );
}
