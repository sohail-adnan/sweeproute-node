import type { ReactNode } from 'react';
import { Button } from '../components/ui/button';
import { PageHead } from '../components/ui/page-head';

// Layout 3 of 6 (DESIGN rule 2): the detail page — a back action, the
// page head, then a stack of panels/ledgers about one record.
export interface DetailPageProps {
  title: string;
  sub?: string;
  backLabel: string;
  onBack: () => void;
  children: ReactNode;
}

export function DetailPage({ title, sub, backLabel, onBack, children }: DetailPageProps) {
  return (
    <>
      <div className="mb-3">
        <Button size="sm" variant="ghost" onClick={onBack}>
          {backLabel}
        </Button>
      </div>
      <PageHead title={title} sub={sub} />
      <div>{children}</div>
    </>
  );
}
