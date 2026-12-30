import { render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { FormField, Input, Select } from './form-field';

describe('FormField', () => {
  it('renders the label, help and control together', () => {
    render(
      <FormField label="Business name" help="Shown to customers.">
        <Input name="tenantName" />
      </FormField>,
    );
    expect(screen.getByText('Business name')).toBeInTheDocument();
    expect(screen.getByText('Shown to customers.')).toBeInTheDocument();
  });

  it('renders the error line as an alert', () => {
    render(
      <FormField label="Mode" error="Pick one.">
        <Select name="mode" />
      </FormField>,
    );
    expect(screen.getByRole('alert')).toHaveTextContent('Pick one.');
  });
});
