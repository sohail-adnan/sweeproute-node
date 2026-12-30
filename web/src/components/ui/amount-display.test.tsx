import { render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import type { Payment } from '../../lib/api/types';
import { AmountDisplay, SplitRail } from './amount-display';

describe('AmountDisplay', () => {
  it('formats smallest units with at least two fraction digits', () => {
    render(<AmountDisplay raw="8700000" decimals={6} symbol="USDC" />);
    expect(screen.getByText('8.70 USDC')).toBeInTheDocument();
  });

  it('says Unavailable for a non-integer amount', () => {
    render(<AmountDisplay raw="not-a-number" decimals={6} symbol="USDC" />);
    expect(screen.getByText('Unavailable')).toBeInTheDocument();
  });
});

describe('SplitRail', () => {
  it('renders the three-way legend with the platform fee note', () => {
    const payment: Payment = {
      id: 'pay-1',
      status: 'complete',
      expectedAmount: '10000000',
      netAmount: '8700000',
      operatorFee: '200000',
      platformFee: '1100000',
      tokenDecimals: 6,
      tokenSymbol: 'USDC',
      orderId: 'inv-1001',
      chainId: 84532,
    };
    render(<SplitRail payment={payment} />);
    expect(screen.getByText('Paid 10.00 USDC')).toBeInTheDocument();
    // The merchant amount appears twice, as in the retired split rail:
    // inside the bar segment (it is wide enough) and in the legend.
    expect(screen.getAllByText('Merchant 8.70')).toHaveLength(2);
    expect(screen.getByText('Operator 0.20')).toBeInTheDocument();
    expect(screen.getByText('Platform 1.10 (USD 1.00 + 1%)')).toBeInTheDocument();
  });
});
