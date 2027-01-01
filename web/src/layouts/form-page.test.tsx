import { render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { FormPage } from './form-page';

// The shared form-page shell (Create invoice, Add merchant and
// Create project render through it). Micro-interaction 10 (button
// to progress): when the caller passes its write mutation and the
// central text table's label pair, the submit button is the shared
// ActionButton — its own loader while pending, the drawn checkmark
// on success. Without a mutation it stays the plain submit button.
describe('FormPage submit button', () => {
  it('renders the plain submit button when no mutation is passed', () => {
    render(
      <FormPage title="Create invoice" submitLabel="Create invoice and QR code" onSubmit={() => undefined}>
        <p>fields</p>
      </FormPage>,
    );
    expect(screen.getByRole('button', { name: 'Create invoice and QR code' })).toBeEnabled();
  });

  it('turns into its own loader while the write is pending', () => {
    const { container } = render(
      <FormPage
        title="Create invoice"
        submitLabel="Create invoice and QR code"
        onSubmit={() => undefined}
        mutation={{ isPending: true, isSuccess: false }}
        labels={{ pending: 'Creating invoice…', success: 'Invoice created' }}
      >
        <p>fields</p>
      </FormPage>,
    );
    const btn = screen.getByRole('button', { name: /Creating invoice/ });
    expect(btn).toBeDisabled();
    expect(container.querySelector('.animate-spin')).toBeInTheDocument();
  });

  it('draws a checkmark on success', () => {
    const { container } = render(
      <FormPage
        title="Create invoice"
        submitLabel="Create invoice and QR code"
        onSubmit={() => undefined}
        mutation={{ isPending: false, isSuccess: true }}
        labels={{ pending: 'Creating invoice…', success: 'Invoice created' }}
      >
        <p>fields</p>
      </FormPage>,
    );
    const btn = screen.getByRole('button', { name: /Invoice created/ });
    expect(btn.querySelector('.button-check-draw')).toBeInTheDocument();
    expect(container.textContent).not.toContain('✓');
  });
});
