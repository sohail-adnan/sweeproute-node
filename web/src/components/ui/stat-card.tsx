import { cn } from '../../lib/utils';

// The standard stat card (DESIGN rule 3): the retired .stat — a panel
// with the accent top border, a tabular number and a muted label.
export interface StatCardProps {
  value: string;
  label: string;
  className?: string;
  /** Micro-interaction 7 (number roll): when true, only the
   *  digits render through the rolling digit cells in index.css,
   *  so a changed total rolls its digits instead of swapping the
   *  whole number. Used by the N-UI1 analytics block, whose totals
   *  change with the range control. */
  rolling?: boolean;
}

/** One rolling digit cell: a column of 0-9 clipped to one digit,
 *  translated so the current digit shows. The strip transition is
 *  the --motion-tab-glide token (300ms) from the theme. */
function RollingDigits({ value }: { value: string }) {
  return (
    <span className="digit-roll" aria-label={value}>
      {value.split('').map((ch, i) =>
        ch >= '0' && ch <= '9' ? (
          <span key={i} className="digit-roll-cell" aria-hidden="true">
            <span className="digit-roll-strip" style={{ transform: `translateY(-${Number(ch)}em)` }}>
              {'0123456789'.split('').map((d) => (
                <span key={d}>{d}</span>
              ))}
            </span>
          </span>
        ) : (
          <span key={i} aria-hidden="true">
            {ch}
          </span>
        ),
      )}
    </span>
  );
}

export function StatCard({ value, label, className, rolling }: StatCardProps) {
  return (
    <div
      className={cn(
        'min-w-0 flex-1 basis-36 rounded-xl border border-line border-t-4 border-t-accent bg-panel p-4 shadow-panel',
        className,
      )}
    >
      <div className="num text-stat font-extrabold">{rolling ? <RollingDigits value={value} /> : value}</div>
      <div className="text-sm text-muted">{label}</div>
    </div>
  );
}
