import { ErrorNote } from './error-note';
import { ListPage } from '../../layouts/list-page';
import { SettingsPage } from '../../layouts/settings-page';
import { text } from '../../config/text';
import { LoadingSkeleton, SkeletonHandoff } from './skeleton';
import { PageHead } from './page-head';

interface PageQueryStateProps {
  page: { title: string; sub: string };
  layout: 'list' | 'settings';
  loading: boolean;
  onRetry: () => void;
}

export function PageQueryState({ page, layout, loading, onRetry }: PageQueryStateProps) {
  // Micro-interaction 1 (skeleton handoff): a page-level loading
  // state shows skeletons in the shape of the page's cards through
  // the shared SkeletonHandoff, never a bare loading line.
  const content = loading ? (
    <SkeletonHandoff loading loadingLabel={text.common.loading} rows={3}>
      {null}
    </SkeletonHandoff>
  ) : (
    <PageQueryError onRetry={onRetry} />
  );
  return layout === 'list' ? (
    <ListPage title={page.title} sub={page.sub}>
      {content}
    </ListPage>
  ) : (
    <SettingsPage title={page.title} sub={page.sub}>
      {content}
    </SettingsPage>
  );
}

export function renderPageQueryState(
  page: PageQueryStateProps['page'],
  layout: PageQueryStateProps['layout'],
  loading: boolean,
  onRetry: () => void,
) {
  return <PageQueryState page={page} layout={layout} loading={loading} onRetry={onRetry} />;
}

export function PageQueryError({ onRetry }: { onRetry: () => void }) {
  return (
    <ErrorNote
      title={text.common.errorTitle}
      body={text.common.errorBody}
      retryLabel={text.common.retry}
      onRetry={onRetry}
    />
  );
}

/** A standalone page whose first read is still in flight: the page
 *  head plus the shared skeleton (micro-interaction 1), in place of
 *  the bare loading line the early-return pages used to render. */
export function PageHeadLoading({
  page,
  label,
  rows,
}: {
  page: { title: string; sub: string };
  label: string;
  rows?: number;
}) {
  return (
    <>
      <PageHead title={page.title} sub={page.sub} />
      <LoadingSkeleton label={label} rows={rows} />
    </>
  );
}
