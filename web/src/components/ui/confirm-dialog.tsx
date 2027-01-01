import { ActionButton, Button } from './button';
import { DialogCloseButton, DialogShell } from './dialog-shell';

// The standard confirm dialog (DESIGN rule 3), on the Radix dialog
// primitive: focus trap, escape to close, aria wiring — the behaviour
// hand-rolled dialogs kept getting wrong. All wording arrives via
// props from the central text module (rule 4).
export interface ConfirmDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  title: string;
  body: string;
  confirmLabel: string;
  cancelLabel: string;
  danger?: boolean;
  onConfirm: () => void;
  // Micro-interaction 10 (button to progress): when the caller
  // passes its write action's state, the confirm button is the
  // shared ActionButton — its own loader while the write is
  // pending, the drawn checkmark on success — and the dialog stays
  // open until the caller or the user closes it, so the success
  // state can actually be seen. Callers that pass no action keep
  // the original confirm-and-close behaviour exactly.
  action?: {
    mutation: { isPending: boolean; isSuccess: boolean };
    labels: { pending: string; success: string };
  };
}

export function ConfirmDialog({
  open,
  onOpenChange,
  title,
  body,
  confirmLabel,
  cancelLabel,
  danger = false,
  onConfirm,
  action,
}: ConfirmDialogProps) {
  return (
    <DialogShell open={open} onOpenChange={onOpenChange} title={title} body={body}>
          <div className="mt-4 flex flex-wrap justify-end gap-2">
            <DialogCloseButton>
              <Button variant="ghost">{cancelLabel}</Button>
            </DialogCloseButton>
            {action ? (
              <ActionButton
                variant={danger ? 'danger' : 'primary'}
                pending={action.mutation.isPending}
                success={action.mutation.isSuccess}
                pendingLabel={action.labels.pending}
                successLabel={action.labels.success}
                onClick={onConfirm}
              >
                {confirmLabel}
              </ActionButton>
            ) : (
              <Button
                variant={danger ? 'danger' : 'primary'}
                onClick={() => {
                  onConfirm();
                  onOpenChange(false);
                }}
              >
                {confirmLabel}
              </Button>
            )}
          </div>
    </DialogShell>
  );
}
