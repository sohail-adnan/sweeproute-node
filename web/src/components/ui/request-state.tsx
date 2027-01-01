import type { ReactNode } from 'react';
import { EmptyState } from './empty-state';
import { ReadState } from './read-state';
import { SkeletonHandoff } from './skeleton';

interface QueryLike {
  error: { message: string } | null;
  isError: boolean;
  isLoading: boolean;
}

interface QueryHandoffProps {
  query: QueryLike;
  loadFailedText: string;
  loadingLabel: string;
  rows: number;
  children: ReactNode;
}

export function QueryHandoff({
  query,
  loadFailedText,
  loadingLabel,
  rows,
  children,
}: QueryHandoffProps) {
  return (
    <>
      {query.isError ? (
        <ReadState
          status="error"
          loadingText={loadingLabel}
          loadFailedText={loadFailedText}
          errorMessage={query.error?.message}
        />
      ) : null}
      <SkeletonHandoff loading={query.isLoading} loadingLabel={loadingLabel} rows={rows}>
        {children}
      </SkeletonHandoff>
    </>
  );
}

export interface PermissionHandoffState {
  pending: boolean;
  permitted: boolean;
  permissionError: boolean;
  unavailableMessage: string;
  deniedMessage: string;
  loadingLabel: string;
  rows: number;
}

interface PermissionHandoffProps extends PermissionHandoffState {
  children: ReactNode;
}

export function PermissionHandoff({
  pending,
  permitted,
  permissionError,
  unavailableMessage,
  deniedMessage,
  loadingLabel,
  rows,
  children,
}: PermissionHandoffProps) {
  if (pending) {
    return (
      <SkeletonHandoff loading loadingLabel={loadingLabel} rows={rows}>
        {null}
      </SkeletonHandoff>
    );
  }
  if (!permitted) {
    return <EmptyState message={permissionError ? unavailableMessage : deniedMessage} />;
  }
  return <>{children}</>;
}

export function PermissionQueryHandoff({
  permission,
  query,
  loadFailedText,
  loadingLabel,
  rows,
  children,
}: {
  permission: PermissionHandoffState;
  query: QueryLike;
  loadFailedText: string;
  loadingLabel: string;
  rows: number;
  children: ReactNode;
}) {
  return (
    <PermissionHandoff {...permission}>
      <QueryHandoff
        query={query}
        loadFailedText={loadFailedText}
        loadingLabel={loadingLabel}
        rows={rows}
      >
        {children}
      </QueryHandoff>
    </PermissionHandoff>
  );
}
