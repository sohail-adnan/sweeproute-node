import { fireEvent, render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { PlannedFormScreen } from './planned-form-screen';

describe('PlannedFormScreen', () => {
  it('renders the head, the planned-state line and the form panel, and submits', () => {
    const onSubmit = vi.fn((event: { preventDefault: () => void }) => event.preventDefault());
    render(
      <PlannedFormScreen
        title="Licence"
        sub="About licences"
        viewTitle="Licence state"
        viewLine="No read route yet."
        panelTitle="Revoke a licence"
        panelSub="Recorded by the cloud"
        onSubmit={onSubmit}
      >
        <button type="submit">Revoke licence</button>
      </PlannedFormScreen>,
    );
    expect(screen.getByRole('heading', { name: 'Licence' })).toBeInTheDocument();
    expect(screen.getByText('No read route yet.')).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: 'Revoke a licence' })).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Revoke licence' }));
    expect(onSubmit).toHaveBeenCalledOnce();
  });
});
