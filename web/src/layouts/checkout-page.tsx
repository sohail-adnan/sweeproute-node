import type { ReactNode } from 'react';
import { text } from '../config/text';

// Layout 6 of 6 (DESIGN rule 2): the checkout page — the standalone
// family. A centred narrow column with the brand and the testnet pill,
// no rail: the public pay page, Login and Setup render in it.
export interface CheckoutPageProps {
  children: ReactNode;
}

export function CheckoutPage({ children }: CheckoutPageProps) {
  return (
    <div className="mx-auto w-full max-w-auth px-4 pb-24 pt-5">
      <header className="mb-4 flex flex-wrap items-center justify-between gap-3">
        <div className="flex min-w-0 items-center gap-3">
          <span
            aria-hidden="true"
            className="flex h-10 w-10 flex-none items-center justify-center rounded-lg bg-accent text-lg font-extrabold text-on-accent"
          >
            {text.brand.mark}
          </span>
          <span className="flex flex-col leading-tight">
            <strong>{text.brand.name}</strong>
            <span className="text-sm text-muted">{text.brand.sub}</span>
          </span>
        </div>
        <span className="whitespace-nowrap rounded-full bg-warn-bg px-3 py-2 text-xs font-extrabold text-warn">
          {text.shell.testnetPill}
        </span>
      </header>
      {children}
    </div>
  );
}
