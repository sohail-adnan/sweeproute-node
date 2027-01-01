import { ErrorNote } from './error-note';
import type { ReactNode } from 'react';
import { OptionalFeatureError } from './optional-feature-error';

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
  if (query.isLoading) return <p className="text-muted">{loadingMessage}</p>;
  if (query.isError) return <OptionalFeatureError error={query.error ?? new Error('unknown error')} />;
  return children;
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
  if (loading) return <p className="text-muted">{loadingMessage}</p>;
  if (error) return error;
  return children;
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
  if (query.isLoading) return <p className="text-muted">{loadingMessage}</p>;
  if (query.isError) return <ErrorNote title={errorTitle} body={query.error?.message ?? ''} />;
  return children;
}
