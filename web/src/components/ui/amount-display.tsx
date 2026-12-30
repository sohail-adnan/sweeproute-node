import { fill, text } from '../../config/text';
import type { Payment } from '../../lib/api/types';
import { formatTokenUnits } from '../../lib/utils';
import { cn } from '../../lib/utils';

// Amount display + the split rail (DESIGN rule 3) — the retired
// splitRail() as components. Amounts are smallest-unit integer strings;
// formatting happens here and nowhere else (DESIGN section 6), and the
// legend wording comes from the central text module (rule 4).

export interface AmountDisplayProps {
  raw: string;
  decimals: number | null | undefined;
  symbol?: string;
  className?: string;
}

export function AmountDisplay({ raw, decimals, symbol, className }: AmountDisplayProps) {
  const formatted = formatTokenUnits(raw, decimals);
  const showSymbol = symbol && formatted !== text.common.unavailable;
  return (
    <span className={cn('num', className)}>
      {formatted}
      {showSymbol ? ' ' + symbol : ''}
    </span>
  );
}

const DIGITS = /^\d+$/;

function percent(part: string | undefined, gross: bigint): number {
  if (gross <= 0n || !DIGITS.test(String(part ?? ''))) return 0;
  return Math.max(0, Math.min(100, Number((BigInt(part as string) * 100n) / gross)));
}

export interface SplitRailProps {
  payment: Payment;
}

export function SplitRail({ payment }: SplitRailProps) {
  const split = payment.split ?? {
    gross: payment.expectedAmount ?? '',
    merchant: payment.netAmount ?? '',
    operator: payment.operatorFee ?? '',
    platform: payment.platformFee ?? '',
  };
  const dec = payment.tokenDecimals;
  const sym =
    typeof payment.tokenSymbol === 'string' && payment.tokenSymbol ? payment.tokenSymbol : text.common.unavailable;
  const gross = DIGITS.test(String(split.gross ?? '')) ? BigInt(split.gross) : 0n;
  const mPct = percent(split.merchant, gross);
  const oPct = percent(split.operator, gross);
  const pPct = Math.max(0, 100 - mPct - oPct);
  const fmt = (v: string) => formatTokenUnits(v, dec);
  const s = text.overview.split;
  return (
    <div className="my-3">
      <div
        className="flex h-9 overflow-hidden rounded-sm text-xs font-extrabold"
        role="img"
        aria-label={fill(s.ariaLabel, {
          merchant: fmt(split.merchant),
          operator: fmt(split.operator),
          platform: fmt(split.platform),
          symbol: sym,
        })}
      >
        <div
          className="min-w-0 overflow-hidden whitespace-nowrap bg-accent px-3 py-2 text-on-accent"
          style={{ width: mPct + '%' }}
        >
          {mPct >= 22 ? fill(s.merchant, { amount: fmt(split.merchant) }) : ''}
        </div>
        <div className="bg-split-operator" style={{ width: Math.max(oPct, 1) + '%' }} />
        <div
          className="min-w-0 overflow-hidden whitespace-nowrap bg-split-platform px-2 py-2 text-center text-on-accent"
          style={{ width: pPct + '%' }}
        >
          {pPct >= 10 ? fmt(split.platform) : ''}
        </div>
      </div>
      <div className="mt-2 flex flex-wrap justify-between gap-2 text-xs text-muted">
        <span>{fill(s.paid, { amount: fmt(split.gross), symbol: sym })}</span>
        <span>{fill(s.merchant, { amount: fmt(split.merchant) })}</span>
        <span>{fill(s.operator, { amount: fmt(split.operator) })}</span>
        <span>{fill(s.platform, { amount: fmt(split.platform), feeNote: s.platformFeeNote })}</span>
      </div>
    </div>
  );
}
