import { render, screen } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { describe, expect, it } from 'vitest';
import type { Payment } from '../../lib/api/types';
import { PaymentRow } from './payment-row';

// The payment row is the retired paymentRow() as a part (packet
// F2): the same title, project/network/amount/received line,
// deposit line, optional split rail, checkout link and badge.
const PAYMENT: Payment = {
  id: 'pay-1',
  projectId: 'p1',
  status: 'confirming',
  expectedAmount: '10000000',
  receivedAmount: '4000000',
  depositAddress: '0x2222222222222222222222222222222222222222',
  netAmount: '8700000',
  operatorFee: '200000',
  platformFee: '1100000',
  tokenDecimals: 6,
  tokenSymbol: 'USDC',
  orderId: 'inv-1001',
  chainId: 84532,
};

function renderRow(props: { withSplit?: boolean; projectName?: string; payment?: Payment }) {
  return render(
    <MemoryRouter>
      <PaymentRow
        payment={props.payment ?? PAYMENT}
        projectName={props.projectName}
        withSplit={props.withSplit}
      />
    </MemoryRouter>,
  );
}

describe('PaymentRow', () => {
  it('renders the retired row: order, project, network, amounts, deposit, badge', () => {
    renderRow({ projectName: 'Acme Store' });
    expect(screen.getByText('Order inv-1001')).toBeInTheDocument();
    expect(
      screen.getByText('Acme Store · Base Sepolia testnet · 10.00 USDC · received 4.00'),
    ).toBeInTheDocument();
    expect(
      screen.getByText('Deposit address 0x2222222222222222222222222222222222222222'),
    ).toBeInTheDocument();
    expect(screen.getByText('Confirming')).toBeInTheDocument();
    const link = screen.getByRole('link', { name: 'Open checkout and QR' });
    expect(link).toHaveAttribute('href', '/checkout/pay-1');
  });

  it('omits the project prefix when no project name is known', () => {
    renderRow({});
    expect(screen.getByText('Base Sepolia testnet · 10.00 USDC · received 4.00')).toBeInTheDocument();
  });

  it('shows the split rail only when asked, and the missing-deposit line', () => {
    const { rerender } = renderRow({});
    expect(screen.queryByText('Paid 10.00 USDC')).not.toBeInTheDocument();
    rerender(
      <MemoryRouter>
        <PaymentRow payment={{ ...PAYMENT, depositAddress: undefined }} withSplit />
      </MemoryRouter>,
    );
    expect(screen.getByText('Paid 10.00 USDC')).toBeInTheDocument();
    expect(screen.getByText('Deposit address unavailable')).toBeInTheDocument();
  });
});
