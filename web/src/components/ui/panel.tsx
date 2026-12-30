import type { ReactNode } from 'react';
import { cn } from '../../lib/utils';

// The standard panel (DESIGN rule 3) — the retired panel() helper as a
// component: one card shape, an optional title and subtitle, token
// colours, radius and shadow only.
export interface PanelProps {
  title?: string;
  sub?: string;
  children: ReactNode;
  className?: string;
}

export function Panel({ title, sub, children, className }: PanelProps) {
  return (
    <section className={cn('mb-4 min-w-0 rounded-panel border border-line bg-panel p-5 shadow-panel', className)}>
      {title ? <h2>{title}</h2> : null}
      {sub ? <p className="mb-2 text-muted">{sub}</p> : null}
      {children}
    </section>
  );
}
