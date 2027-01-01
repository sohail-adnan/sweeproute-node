import * as Dialog from '@radix-ui/react-dialog';
import type { ReactNode } from 'react';

// The one modal shell (DESIGN rule 3), on the Radix dialog
// primitive: focus trap, escape to close, aria wiring — the
// behaviour hand-rolled dialogs kept getting wrong. Every dialog
// renders through here so the shell exists exactly once; callers
// supply title, body and their own content below the description.
export function DialogShell({
  open,
  onOpenChange,
  title,
  body,
  children,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  title: string;
  body: string;
  children: ReactNode;
}) {
  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog.Portal>
        <Dialog.Overlay className="fixed inset-0 bg-ink opacity-40" />
        <Dialog.Content className="fixed inset-x-4 top-1/2 mx-auto w-full max-w-sm -translate-y-1/2 rounded-panel border border-line bg-panel p-5 shadow-panel">
          <Dialog.Title>{title}</Dialog.Title>
          <Dialog.Description className="mt-2 text-muted">{body}</Dialog.Description>
          {children}
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

// The shell's close button, for dialogs whose footer carries a
// cancel control: wraps the caller's button in the Radix close
// primitive so dismissal behaviour is the shell's, not the page's.
export function DialogCloseButton({ children }: { children: ReactNode }) {
  return <Dialog.Close asChild>{children}</Dialog.Close>;
}
