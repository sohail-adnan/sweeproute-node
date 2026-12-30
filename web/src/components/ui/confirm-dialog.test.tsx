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
