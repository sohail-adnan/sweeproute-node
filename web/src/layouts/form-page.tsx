import type { ReactNode } from 'react';
import { Button } from '../components/ui/button';
import { PageHead } from '../components/ui/page-head';
import { Panel } from '../components/ui/panel';

// Layout 4 of 6 (DESIGN rule 2): the form page — page head, one panel
// holding the field set, a form-level error line, and the submit row.
// Fields are FormField parts; the form owns no markup of its own.
export interface FormPageProps {
  title: string;
  sub?: string;
  submitLabel: string;
  error?: string;
  onSubmit: () => void;
  children: ReactNode;
}

export function FormPage({ title, sub, submitLabel, error, onSubmit, children }: FormPageProps) {
  return (
    <>
      <PageHead title={title} sub={sub} />
      <Panel>
        <form
          onSubmit={(event) => {
            event.preventDefault();
            onSubmit();
          }}
        >
          {children}
          {error ? (
            <p role="alert" className="min-h-4 font-bold text-danger">
              {error}
            </p>
          ) : null}
          <Button variant="primary" type="submit">
            {submitLabel}
          </Button>
        </form>
      </Panel>
    </>
  );
}
