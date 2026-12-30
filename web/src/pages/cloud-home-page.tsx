import { Badge } from '../components/ui/badge';
import { LedgerRow } from '../components/ui/ledger-row';
import { PageHead } from '../components/ui/page-head';
import { Panel } from '../components/ui/panel';
import { fill, text } from '../config/text';
import { cloudEdition } from '../editions/cloud';

// The cloud edition's home (story U0) — the one cloud screen that
// exists in framework form tonight. It renders inside the shared
// shell and lists this edition's planned screens from the cloud
// route registry (src/editions/cloud.ts): each arrives with its
// C-story, and until then is shown honestly as planned. Nothing
// here calls an API — the cloud screens bind their routes in their
// own stories.
export function CloudHomePage() {
  const home = cloudEdition.routes.find((r) => r.id === 'cloud-overview');
  const planned = cloudEdition.routes.filter((r) => r.status === 'planned' && r.layout === 'shell');
  return (
    <>
      <PageHead title={home?.title ?? text.cloudConsole.title} sub={text.cloudConsole.sub} />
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
