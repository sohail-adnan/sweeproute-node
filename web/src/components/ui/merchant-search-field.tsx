import { FormField, Input } from './form-field';
import { EmptyState } from './empty-state';
import { Panel } from './panel';
import { text } from '../../config/text';
import { filterBySearch, type MerchantSearchState } from '../../lib/api/hooks';
import type { SearchKind } from '../../lib/api/types';
import { Fragment } from 'react';
import type { ReactNode } from 'react';
import { ListPage } from '../../layouts/list-page';
import { pageById, type PageDef } from '../../config/nav';
import { useNavigate } from 'react-router-dom';
import { Button } from './button';

export function MerchantSearchField({ search }: { search: MerchantSearchState }) {
  if (!search.canSearch) return null;
  const t = text.merchantSearch;
  return (
    <div className="mb-4 max-w-sm">
      <FormField label={t.label}>
        <Input
          type="search"
          value={search.query}
          placeholder={t.placeholder}
          onChange={(event) => search.setQuery(event.target.value)}
        />
      </FormField>
      {search.isLoading ? <p className="mt-1 text-sm text-muted">{t.loading}</p> : null}
      {search.isError ? <p className="mt-1 text-sm text-danger" role="status">{t.error}</p> : null}
    </div>
  );
}

export function MerchantSearchEmptyState({
  search,
  emptyMessage,
}: {
  search: MerchantSearchState;
  emptyMessage: string;
}) {
  return <EmptyState message={merchantSearchEmptyMessage(search, emptyMessage)} />;
}

export interface MerchantSearchListProps<T extends { id: string }> {
  items: T[];
  search: MerchantSearchState;
  kind: SearchKind;
  emptyMessage: string;
  renderItem: (row: T) => ReactNode;
}

export function MerchantSearchList<T extends { id: string }>({
  items,
  search,
  kind,
  emptyMessage,
  renderItem,
}: MerchantSearchListProps<T>) {
  const rows = filterBySearch(items, search, kind);
  return (
    <>
      <MerchantSearchField search={search} />
      {rows.length === 0 ? (
        <MerchantSearchEmptyState search={search} emptyMessage={emptyMessage} />
      ) : (
        <div>
          {rows.map((row) => (
            <Fragment key={row.id}>{renderItem(row)}</Fragment>
          ))}
        </div>
      )}
    </>
  );
}

export function merchantSearchList<T extends { id: string }>(
  items: T[],
  search: MerchantSearchState,
  kind: SearchKind,
  emptyMessage: string,
  renderItem: (row: T) => ReactNode,
): MerchantSearchListProps<T> {
  return { items, search, kind, emptyMessage, renderItem };
}

export function MerchantSearchPage<T extends { id: string }>({
  page,
  panelTitle,
  panelSub,
  list,
  actions,
  primaryAction,
}: {
  page: PageDef;
  panelTitle: string;
  panelSub?: string;
  list: MerchantSearchListProps<T>;
  actions?: ReactNode;
  primaryAction?: { label: string; pageId: string };
}) {
  const navigate = useNavigate();
  return (
    <ListPage title={page.title} sub={page.sub}>
      <Panel title={panelTitle} sub={panelSub}>
        <MerchantSearchList {...list} />
        {primaryAction ? (
          <div className="mt-3 flex flex-wrap gap-2">
            <Button
              variant="primary"
              onClick={() => navigate(pageById(primaryAction.pageId).path)}
            >
              {primaryAction.label}
            </Button>
          </div>
        ) : actions ? (
          <div className="mt-3 flex flex-wrap gap-2">{actions}</div>
        ) : null}
      </Panel>
    </ListPage>
  );
}

export function merchantSearchEmptyMessage(search: MerchantSearchState, emptyMessage: string): string {
  return search.hasQuery && !search.isLoading && !search.isError
    ? text.merchantSearch.noResults
    : emptyMessage;
}
