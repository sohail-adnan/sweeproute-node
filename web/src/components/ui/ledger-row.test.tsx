import { render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { LedgerRow } from './ledger-row';

describe('LedgerRow', () => {
  it('renders label, supporting line and value', () => {
    render(
      <LedgerRow label="Business" sub="Registered name">
        Acme Payments
      </LedgerRow>,
    );
    expect(screen.getByText('Business')).toBeInTheDocument();
    expect(screen.getByText('Registered name')).toBeInTheDocument();
    expect(screen.getByText('Acme Payments')).toBeInTheDocument();
  });
});
