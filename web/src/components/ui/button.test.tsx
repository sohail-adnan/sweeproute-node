import { render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { Button } from './button';

describe('Button', () => {
  it('renders its label and the primary token classes', () => {
    render(<Button variant="primary">Create invoice</Button>);
    const btn = screen.getByRole('button', { name: 'Create invoice' });
    expect(btn).toBeInTheDocument();
    expect(btn.className).toContain('bg-accent');
    expect(btn.className).toContain('text-on-accent');
  });

  it('defaults to a non-submit button', () => {
    render(<Button>Plain</Button>);
    expect(screen.getByRole('button', { name: 'Plain' })).toHaveAttribute('type', 'button');
  });
});
