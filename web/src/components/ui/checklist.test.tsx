import { fireEvent, render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { Checklist, type ChecklistItem } from './checklist';

describe('Checklist', () => {
  it('shows Done without a button for finished steps, and an action for open steps', () => {
    const onAction = vi.fn();
    const items: ChecklistItem[] = [
      { id: 'a', label: 'Finished step', hint: 'Proven.', done: true },
      { id: 'b', label: 'Open step', hint: 'Not yet.', done: false, actionLabel: 'Open page', onAction },
    ];
    render(<Checklist items={items} doneLabel="Done" toDoLabel="To do" />);
    expect(screen.getByText('Done')).toBeInTheDocument();
    expect(screen.getByText('To do')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Open page' }));
    expect(onAction).toHaveBeenCalledOnce();
  });
});
