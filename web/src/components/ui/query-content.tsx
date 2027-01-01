import { ErrorNote } from './error-note';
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
