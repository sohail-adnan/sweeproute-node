import { render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { PageHead } from './page-head';

describe('PageHead', () => {
  it('renders the title, subtitle and actions', () => {
    render(<PageHead title="Invoices" sub="Every order." actions={<button type="button">New</button>} />);
    expect(screen.getByRole('heading', { name: 'Invoices' })).toBeInTheDocument();
    expect(screen.getByText('Every order.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'New' })).toBeInTheDocument();
  });
});
