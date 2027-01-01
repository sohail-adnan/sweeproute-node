import { fireEvent, render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { ConfirmDialog } from './confirm-dialog';

describe('ConfirmDialog', () => {
  it('renders title and body when open, and confirms', () => {
    const onConfirm = vi.fn();
    render(
      <ConfirmDialog
        open
        onOpenChange={() => undefined}
        title="Remove this merchant?"
        body="The merchant keeps their wallet."
        confirmLabel="Remove merchant"
        cancelLabel="Keep merchant"
        onConfirm={onConfirm}
      />,
    );
    expect(screen.getByText('Remove this merchant?')).toBeInTheDocument();
    expect(screen.getByText('The merchant keeps their wallet.')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Remove merchant' }));
    expect(onConfirm).toHaveBeenCalledOnce();
  });

  // Micro-interaction 10 (button to progress): with an action
  // state passed, the confirm button is the shared ActionButton —
  // its own loader while pending, the drawn checkmark on success —
  // and the dialog stays open so the success state can be seen.
  it('shows the action progress on the confirm button and stays open', () => {
    const onConfirm = vi.fn();
    const onOpenChange = vi.fn();
    const { rerender } = render(
      <ConfirmDialog
        open
        onOpenChange={onOpenChange}
        title="Rotate this key?"
        body="The old key stops working at once."
        confirmLabel="Rotate key"
        cancelLabel="Keep current key"
        action={{ mutation: { isPending: true, isSuccess: false }, labels: { pending: 'Rotating key…', success: 'Key rotated' } }}
        onConfirm={onConfirm}
      />,
    );
    const pendingButton = screen.getByRole('button', { name: /Rotating key/ });
    expect(pendingButton).toBeDisabled();
    // The dialog renders in a portal, so the spinner is queried on
    // the document, not on the render container.
    expect(document.querySelector('.animate-spin')).toBeInTheDocument();

    rerender(
      <ConfirmDialog
        open
        onOpenChange={onOpenChange}
        title="Rotate this key?"
        body="The old key stops working at once."
        confirmLabel="Rotate key"
        cancelLabel="Keep current key"
        action={{ mutation: { isPending: false, isSuccess: true }, labels: { pending: 'Rotating key…', success: 'Key rotated' } }}
        onConfirm={onConfirm}
      />,
    );
    const successButton = screen.getByRole('button', { name: /Key rotated/ });
    expect(successButton.querySelector('.button-check-draw')).toBeInTheDocument();
    fireEvent.click(successButton);
    expect(onConfirm).toHaveBeenCalledOnce();
    expect(onOpenChange).not.toHaveBeenCalledWith(false);
  });

  it('renders nothing when closed', () => {
    render(
      <ConfirmDialog
        open={false}
        onOpenChange={() => undefined}
        title="Hidden"
        body="Hidden body"
        confirmLabel="Yes"
        cancelLabel="No"
        onConfirm={() => undefined}
      />,
    );
    expect(screen.queryByText('Hidden')).not.toBeInTheDocument();
  });
});
