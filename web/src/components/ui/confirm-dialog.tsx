import * as Dialog from '@radix-ui/react-dialog';
import { Button } from './button';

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
}: ConfirmDialogProps) {
  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog.Portal>
        <Dialog.Overlay className="fixed inset-0 bg-ink opacity-40" />
        <Dialog.Content className="fixed inset-x-4 top-1/2 mx-auto w-full max-w-sm -translate-y-1/2 rounded-panel border border-line bg-panel p-5 shadow-panel">
          <Dialog.Title>{title}</Dialog.Title>
          <Dialog.Description className="mt-2 text-muted">{body}</Dialog.Description>
          <div className="mt-4 flex flex-wrap justify-end gap-2">
            <Dialog.Close asChild>
              <Button variant="ghost">{cancelLabel}</Button>
            </Dialog.Close>
            <Button
              variant={danger ? 'danger' : 'primary'}
              onClick={() => {
                onConfirm();
                onOpenChange(false);
              }}
            >
              {confirmLabel}
            </Button>
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
