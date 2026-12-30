import { Link } from 'react-router-dom';
import { chainName } from '../../config/chains';
import { fill, text } from '../../config/text';
import type { Payment } from '../../lib/api/types';
import { formatTokenUnits } from '../../lib/utils';
import { SplitRail } from './amount-display';
import { StatusBadge } from './badge';
import { Button } from './button';

// The payment row (packet F2) — the retired paymentRow() as a
// standard part: order title, the project / network / amount /
// received line, the deposit address, the split rail when the caller
// asks for it, the checkout link, and the status badge on the side.
// Invoices renders it without the split, Transactions with it — one
// part, both pages, exactly as the retired helper served both.
export interface PaymentRowProps {
  payment: Payment;
  projectName?: string;
  withSplit?: boolean;
}

export function PaymentRow({ payment, projectName, withSplit = false }: PaymentRowProps) {
  const t = text.money.paymentRow;
  const symbol =
    typeof payment.tokenSymbol === 'string' && payment.tokenSymbol
      ? payment.tokenSymbol
      : text.common.unavailable;
  const line =
    (projectName ? projectName + ' · ' : '') +
    chainName(payment.chainId) +
    ' · ' +
    formatTokenUnits(payment.expectedAmount ?? '', payment.tokenDecimals) +
    ' ' +
    symbol +
    ' · received ' +
    formatTokenUnits(payment.receivedAmount ?? '', payment.tokenDecimals);
  return (
    <div className="flex items-start justify-between gap-4 border-b border-line py-3 last:border-b-0">
      <div className="min-w-0">
        <div className="font-bold wrap-anywhere">{fill(t.order, { orderId: payment.orderId ?? '' })}</div>
        <div className="text-sm text-muted wrap-anywhere">{line}</div>
        <div className="text-sm text-muted wrap-anywhere">
          {payment.depositAddress
            ? fill(t.depositAddress, { address: payment.depositAddress })
            : t.depositMissing}
        </div>
        {withSplit ? <SplitRail payment={payment} /> : null}
        <div className="mt-2 flex flex-wrap gap-2">
          <Button asChild variant="ghost" size="sm">
            <Link to={'/checkout/' + encodeURIComponent(payment.id)}>{t.openCheckout}</Link>
          </Button>
        </div>
      </div>
      <div className="flex-none">
        <StatusBadge status={payment.status} />
      </div>
    </div>
  );
}
