import type { ReactNode } from 'react';

// The standard page head (DESIGN rule 3): the title and subtitle every
// layout opens with. Title/sub arrive from the navigation registry via
// the page — never typed into a layout.
export interface PageHeadProps {
  title: string;
  sub?: string;
  actions?: ReactNode;
}

export function PageHead({ title, sub, actions }: PageHeadProps) {
  return (
    <div className="mb-4 flex flex-wrap items-start justify-between gap-3">
      <div className="min-w-0">
        <h1>{title}</h1>
        {sub ? <p className="text-muted">{sub}</p> : null}
      </div>
      {actions ? <div className="flex flex-wrap gap-2">{actions}</div> : null}
    </div>
  );
}
