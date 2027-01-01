import { ErrorNote } from './error-note';
import { ListPage } from '../../layouts/list-page';
import { SettingsPage } from '../../layouts/settings-page';
import { text } from '../../config/text';

interface PageQueryStateProps {
  page: { title: string; sub: string };
  layout: 'list' | 'settings';
  loading: boolean;
  onRetry: () => void;
}

export function PageQueryState({ page, layout, loading, onRetry }: PageQueryStateProps) {
  const content = loading ? (
    <p className="text-muted">{text.common.loading}</p>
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
