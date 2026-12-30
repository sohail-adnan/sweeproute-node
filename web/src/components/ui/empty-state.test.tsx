import { render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { EmptyState } from './empty-state';

describe('EmptyState', () => {
  it('renders the message and its action', () => {
    render(<EmptyState message="No payments yet." action={<button type="button">Create invoice</button>} />);
    expect(screen.getByText('No payments yet.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Create invoice' })).toBeInTheDocument();
  });
});
