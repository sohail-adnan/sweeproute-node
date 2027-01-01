import type { ReactNode } from 'react';
import { Link } from 'react-router-dom';
import { ActionButton, Button } from '../components/ui/button';
import { PageHead } from '../components/ui/page-head';
import { Panel } from '../components/ui/panel';

export function FormPageBackLink({ to, label }: { to: string; label: string }) {
  return (
    <div className="mb-3">
      <Button asChild size="sm" variant="ghost">
        <Link to={to}>{label}</Link>
      </Button>
    </div>
  );
}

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
  // Micro-interaction 10 (button to progress): when the caller
  // passes its write mutation and the label pair from the central
  // text table, the submit button is the shared ActionButton — its
  // own loader while pending, the drawn checkmark on success.
  // Callers that pass no mutation keep the plain submit button.
  mutation?: { isPending: boolean; isSuccess: boolean };
  labels?: { pending: string; success: string };
}

export function FormPage({
  title,
  sub,
  submitLabel,
  error,
  onSubmit,
  children,
  mutation,
  labels,
}: FormPageProps) {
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
          {mutation && labels ? (
            <ActionButton
              variant="primary"
              type="submit"
              pending={mutation.isPending}
              success={mutation.isSuccess}
              pendingLabel={labels.pending}
              successLabel={labels.success}
            >
              {submitLabel}
            </ActionButton>
          ) : (
            <Button variant="primary" type="submit">
              {submitLabel}
            </Button>
          )}
        </form>
      </Panel>
    </>
  );
}
