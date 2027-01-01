import type { ReactNode } from 'react';
import { PageHead } from '../components/ui/page-head';

// Layout 2 of 6 (DESIGN rule 2): the list page — page head, optional
// actions, then the list content (a DataTable or ledger inside a Panel,
// with the caller's EmptyState when there is nothing to list).
export interface ListPageProps {
  title: string;
  sub?: string;
  actions?: ReactNode;
  children: ReactNode;
}

export function ListPage({ title, sub, actions, children }: ListPageProps) {
  return (
    <>
      <PageHead title={title} sub={sub} actions={actions} />
      {children}
    </>
  );
}

export function RegisteredListPage({
  page,
  actions,
  children,
}: {
  page: Pick<ListPageProps, 'title' | 'sub'>;
  actions?: ReactNode;
  children: ReactNode;
}) {
  return (
    <ListPage title={page.title} sub={page.sub} actions={actions}>
      {children}
    </ListPage>
  );
}
