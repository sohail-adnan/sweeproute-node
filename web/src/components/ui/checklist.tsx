import { Badge } from './badge';
import { Button } from './button';

// The standard setup checklist (DESIGN rule 3): one row per step, a
// status badge on the right, and — while a step is open — a button to
// the page that does it. This is the PR 316 Overview checklist as a
// reusable part; the done-rules are worked out by the page from the
// node's own records, exactly as setupChecklist() did.
export interface ChecklistItem {
  id: string;
  label: string;
  hint: string;
  done: boolean;
  actionLabel?: string;
  onAction?: () => void;
}

export interface ChecklistProps {
  items: ChecklistItem[];
  doneLabel: string;
  toDoLabel: string;
}

export function Checklist({ items, doneLabel, toDoLabel }: ChecklistProps) {
  return (
    <div>
      {items.map((item) => (
        <div key={item.id} className="flex items-center justify-between gap-4 border-b border-line py-3 last:border-b-0">
          <div className="min-w-0">
            <div className="font-bold wrap-anywhere">{item.label}</div>
            <div className="text-sm text-muted wrap-anywhere">{item.hint}</div>
          </div>
          <div className="flex flex-none items-center gap-2">
            <Badge tone={item.done ? 'ok' : 'neutral'}>{item.done ? doneLabel : toDoLabel}</Badge>
            {!item.done && item.actionLabel && item.onAction ? (
              <Button size="sm" variant="ghost" onClick={item.onAction}>
                {item.actionLabel}
              </Button>
            ) : null}
          </div>
        </div>
      ))}
    </div>
  );
}
