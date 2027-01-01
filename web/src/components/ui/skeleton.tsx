import type { ReactNode } from 'react';

export interface SkeletonHandoffProps {
  loading: boolean;
  loadingLabel: string;
  rows?: number;
  children: ReactNode;
}

export function SkeletonHandoff({ loading, loadingLabel, rows = 2, children }: SkeletonHandoffProps) {
  if (!loading) return <div className="skeleton-crossfade">{children}</div>;

  return (
    <div role="status" aria-label={loadingLabel} aria-busy="true" className="space-y-3">
      {Array.from({ length: rows }, (_, index) => (
        <div key={index} aria-hidden="true" className="animate-pulse rounded-lg border border-line bg-panel p-4">
          <div className="h-3 w-1/2 rounded-sm bg-neutral-bg" />
          <div className="mt-3 h-3 w-3/4 rounded-sm bg-neutral-bg" />
        </div>
      ))}
    </div>
  );
}
