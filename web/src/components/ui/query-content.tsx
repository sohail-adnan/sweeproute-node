import { ErrorNote } from './error-note';
import { Panel } from './panel';
import type { ReactNode } from 'react';
import { OptionalFeatureError } from './optional-feature-error';
import { SkeletonHandoff } from './skeleton';

// Micro-interaction 1 (skeleton handoff): every shared query-content
// wrapper shows skeletons in the shape of the content through the
// shared SkeletonHandoff and crossfades to the real content over the
// handoff duration token, so any screen rendering through these
// wrappers inherits the interaction — no per-page loading text.

interface QueryResult {
  isLoading: boolean;
  isError: boolean;
  error: Error | null;
}

export function OptionalFeatureQueryContent({
  query,
  loadingMessage,
  children,
}: {
  query: QueryResult;
  loadingMessage: string;
  children: ReactNode;
}) {
  if (query.isError) return <OptionalFeatureError error={query.error ?? new Error('unknown error')} />;
  return (
    <SkeletonHandoff loading={query.isLoading} loadingLabel={loadingMessage}>
      {children}
    </SkeletonHandoff>
  );
}

export function QueryContent({
  loading,
  loadingMessage,
  error,
  children,
}: {
  loading: boolean;
  loadingMessage: string;
  error: ReactNode | null;
  children: ReactNode;
}) {
  if (error && !loading) return error;
  return (
    <SkeletonHandoff loading={loading} loadingLabel={loadingMessage}>
      {children}
    </SkeletonHandoff>
  );
}

export function TitledQueryContent({
  query,
  loadingMessage,
  errorTitle,
  children,
}: {
  query: QueryResult;
  loadingMessage: string;
  errorTitle: string;
  children: ReactNode;
}) {
  if (query.isError) return <ErrorNote title={errorTitle} body={query.error?.message ?? ''} />;
  return (
    <SkeletonHandoff loading={query.isLoading} loadingLabel={loadingMessage}>
      {children}
    </SkeletonHandoff>
  );
}

// The shared dashboard panel skeleton (cleanup: dashboard pages
// dedup): one panel whose body is the optional-feature query
// content for a single read — the Panel -> OptionalFeatureQueryContent
// shape the Alerts, Backup, Cloud, Deliveries, Health and Watcher
// pages all repeated. The panel's three strings arrive as the
// page's own central-text object, so each page keeps its wording in
// the text module and only the structure lives here, once.
export interface PanelText {
  panelTitle: string;
  panelSub: string;
  loading: string;
}

export interface QueryPanelProps {
  panel: PanelText;
  query: QueryResult;
  children: ReactNode;
  /** Content rendered inside the panel after the query content
   *  (for example a page's status line under its list). */
  after?: ReactNode;
}

export function QueryPanel({ panel, query, children, after }: QueryPanelProps) {
  return (
    <Panel title={panel.panelTitle} sub={panel.panelSub}>
      <OptionalFeatureQueryContent query={query} loadingMessage={panel.loading}>
        {children}
      </OptionalFeatureQueryContent>
      {after}
    </Panel>
  );
}
