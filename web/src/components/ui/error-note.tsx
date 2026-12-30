import { Button } from './button';

// The standard error note (DESIGN section 5/6 patterns): a failed read
// shows what failed in plain English and offers a retry — never a raw
// code, never a blank page. Title/body arrive via props (rule 4).
export interface ErrorNoteProps {
  title: string;
  body: string;
  retryLabel?: string;
  onRetry?: () => void;
}

export function ErrorNote({ title, body, retryLabel, onRetry }: ErrorNoteProps) {
  return (
    <div role="alert" className="mb-4 rounded-xl border border-danger bg-err-bg p-4">
      <p className="font-extrabold text-danger">{title}</p>
      <p className="mt-1">{body}</p>
      {onRetry && retryLabel ? (
        <div className="mt-3">
          <Button size="sm" variant="ghost" onClick={onRetry}>
            {retryLabel}
          </Button>
        </div>
      ) : null}
    </div>
  );
}
