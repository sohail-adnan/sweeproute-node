import type { ReactNode } from 'react';

// The standard empty state (DESIGN rule 3): a plain-English sentence
// saying what will appear here, plus an optional action. The sentence
// arrives via props from the central text module (rule 4) — an empty
// state is product wording, not a component detail.
export interface EmptyStateProps {
  message: string;
  action?: ReactNode;
}

export function EmptyState({ message, action }: EmptyStateProps) {
  return (
    <div className="py-4">
      <p className="text-muted">{message}</p>
      {action ? <div className="mt-3 flex flex-wrap gap-2">{action}</div> : null}
    </div>
  );
}
