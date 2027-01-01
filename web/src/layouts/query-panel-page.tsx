import type { ReactNode } from 'react';
import { QueryPanel, type PanelText } from '../components/ui/query-content';
import { ListPage, type ListPageProps } from './list-page';

// The shared dashboard list-page skeleton (cleanup: dashboard pages
// dedup): the list layout around one QueryPanel — the shape the
// Alerts, Backup, Deliveries, Health and Watcher pages all repeated
// as Layout -> Panel -> OptionalFeatureQueryContent. Each page keeps
// its own data hooks, text and content; only the structure lives
// here, once. The Cloud page, a settings layout with further panels,
// renders the same QueryPanel for its first panel.
export interface QueryPanelPageProps {
  page: Pick<ListPageProps, 'title' | 'sub'>;
  panel: PanelText;
  query: { isLoading: boolean; isError: boolean; error: Error | null };
  actions?: ReactNode;
  children: ReactNode;
  after?: ReactNode;
}

export function QueryPanelPage({ page, panel, query, actions, children, after }: QueryPanelPageProps) {
  return (
    <ListPage title={page.title} sub={page.sub} actions={actions}>
      <QueryPanel panel={panel} query={query} after={after}>
        {children}
      </QueryPanel>
    </ListPage>
  );
}
