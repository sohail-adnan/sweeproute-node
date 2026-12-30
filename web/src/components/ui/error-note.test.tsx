import { fireEvent, render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { ErrorNote } from './error-note';

describe('ErrorNote', () => {
  it('shows the failure and fires the retry', () => {
    const onRetry = vi.fn();
    render(<ErrorNote title="Something went wrong" body="Try again." retryLabel="Try again" onRetry={onRetry} />);
    expect(screen.getByRole('alert')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Try again' }));
    expect(onRetry).toHaveBeenCalledOnce();
  });
});
