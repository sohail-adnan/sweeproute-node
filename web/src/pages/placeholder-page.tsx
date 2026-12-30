import { Badge } from '../components/ui/badge';
import { PageHead } from '../components/ui/page-head';
import { Panel } from '../components/ui/panel';
import { text } from '../config/text';

// The honest placeholder for a page whose port packet has not landed
// yet — the product's own "planned" pattern from the retired Merchant
// view stub. Routes exist from day one so navigation never breaks;
// the migration plan (MIGRATION.md) sequences the real ports.
export interface PlaceholderPageProps {
  title: string;
  sub?: string;
}

export function PlaceholderPage({ title, sub }: PlaceholderPageProps) {
  return (
    <>
      <PageHead title={title} sub={sub} />
      <Panel>
        <Badge tone="neutral">{text.placeholder.badge}</Badge>
        <p className="mt-3 text-muted">{text.placeholder.note}</p>
      </Panel>
    </>
  );
}
