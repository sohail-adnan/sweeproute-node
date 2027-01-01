import type { ReactNode } from 'react';

// The standard ledger row (DESIGN rule 3): label (with an optional
// supporting line) on the left, value on the right, hairline between
// rows — the retired ledgerRow() helper as a component.
export interface LedgerRowProps {
  label: string;
  sub?: string;
  children?: ReactNode;
}

/** One record's fields as ledger rows: the shared shape every
 *  detail record (operator, payout, …) renders through, so the
 *  row sequence lives here once instead of being re-typed per page. */
export interface LedgerRowData {
  label: string;
  value: ReactNode;
}

export function LedgerRows({ rows }: { rows: LedgerRowData[] }) {
  return (
    <>
      {rows.map((row) => (
        <LedgerRow key={row.label} label={row.label}>
          {row.value}
        </LedgerRow>
      ))}
    </>
  );
}

export function LedgerRow({ label, sub, children }: LedgerRowProps) {
  return (
    <div className="flex items-start justify-between gap-4 border-b border-line py-3 last:border-b-0">
      <div className="min-w-0">
        <div className="font-bold wrap-anywhere">{label}</div>
        {sub ? <div className="text-sm text-muted wrap-anywhere">{sub}</div> : null}
      </div>
      {children ? <div className="w-1/2 flex-none text-right wrap-anywhere">{children}</div> : null}
    </div>
  );
}
