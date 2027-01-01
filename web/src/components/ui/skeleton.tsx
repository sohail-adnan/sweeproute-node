import type { ReactNode } from 'react';

// Micro-interaction 1 (skeleton handoff): while a read is in flight
// this shows skeleton blocks in the shape of the real cards (a panel
// with two text lines each), then crossfades to the real content over
// the --motion-handoff duration token from src/theme/tokens.json —
// the one home for that duration. Every shared page-state and
// query-content component routes its loading state through here, so
// a screen inherits the interaction by using the shared components.

export interface SkeletonHandoffProps {
  loading: boolean;
  loadingLabel: string;
  rows?: number;
  children: ReactNode;
}

/** The loading half of the handoff on its own: the one call a
 *  screen makes for a read that is still in flight, so the skeleton
 *  call shape is written once here and never copied per page. */
export function LoadingSkeleton({ label, rows = 2 }: { label: string; rows?: number }) {
  return (
    <SkeletonHandoff loading loadingLabel={label} rows={rows}>
      {null}
    </SkeletonHandoff>
  );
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
