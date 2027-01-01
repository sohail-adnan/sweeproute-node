import { render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { ActionButton, Button } from './button';

describe('Button', () => {
  it('renders its label and the primary token classes', () => {
    render(<Button variant="primary">Create invoice</Button>);
    const btn = screen.getByRole('button', { name: 'Create invoice' });
    expect(btn).toBeInTheDocument();
    expect(btn.className).toContain('bg-accent');
    expect(btn.className).toContain('text-on-accent');
  });

  // Micro-interaction 10 (button to progress): the button turns
  // into its own loader while pending, then draws a checkmark on
  // success — an animated SVG stroke, never a printed tick.
  it('turns into its own loader while pending', () => {
    const { container } = render(
      <ActionButton pending pendingLabel="Paying…" successLabel="Paid">
        Pay
      </ActionButton>,
    );
    const btn = screen.getByRole('button', { name: /Paying/ });
    expect(btn).toBeDisabled();
    expect(container.querySelector('.animate-spin')).toBeInTheDocument();
  });

  it('draws a checkmark on success', () => {
    const { container } = render(
      <ActionButton pending={false} success pendingLabel="Paying…" successLabel="Paid">
        Pay
      </ActionButton>,
    );
    expect(screen.getByRole('button', { name: /Paid/ })).toBeInTheDocument();
    const check = container.querySelector('.button-check-draw');
    expect(check).toBeInTheDocument();
    expect(check?.tagName.toLowerCase()).toBe('path');
    expect(container.textContent).not.toContain('✓');
  });

  it('defaults to a non-submit button', () => {
    render(<Button>Plain</Button>);
    expect(screen.getByRole('button', { name: 'Plain' })).toHaveAttribute('type', 'button');
  });
});
