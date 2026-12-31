import { EmptyState } from '../components/ui/empty-state';
import { LedgerRow } from '../components/ui/ledger-row';
import { ReadState } from '../components/ui/read-state';
import { fill, text } from '../config/text';
import type { WalletRegistryEntry, WalletRegistryKind } from '../lib/api/types';

// Shared pieces of the Wallet registry screen (story N4), split
// out of wallet-registry-page.tsx in the cloud-secrets-table
// pattern: the served-value formatters, the read-state line every
// panel shares, and the wallet head (identifier line plus status
// line) that both the wallet rows and the wallet detail render.

export function kindLabel(kind: WalletRegistryKind): string {
  const t = text.walletRegistry.wallet;
  return kind.kind === 'stablecoin'
    ? fill(t.kindStablecoin, { chain: kind.chain })
    : fill(t.kindFiat, { rail: kind.rail });
}

export function minor(value: number | null | undefined): string {
  return value === null || value === undefined ? text.walletRegistry.wallet.notSet : String(value);
}

/** A served unix-seconds time as the operator's local time. */
export function unixTime(atSeconds: number): string {
  return new Date(atSeconds * 1000).toLocaleString();
}

export function readStatus(query: { isLoading: boolean; isError: boolean }): 'loading' | 'error' | 'ready' {
  return query.isLoading ? 'loading' : query.isError ? 'error' : 'ready';
}

/** The read state of one list panel: the shared ReadState line,
 *  then the empty note when the read served no rows. The failure
 *  line defaults to this screen's own; another screen sharing the
 *  shape (the Fiat rails console, story N5) passes its own. */
export function SectionState({
  status,
  errorMessage,
  isEmpty,
  emptyMessage,
  loadFailedText = text.walletRegistry.loadFailed,
}: {
  status: 'loading' | 'error' | 'ready';
  errorMessage?: string;
  isEmpty: boolean;
  emptyMessage: string;
  loadFailedText?: string;
}) {
  return (
    <>
      <ReadState
        status={status}
        loadingText={text.common.loading}
        loadFailedText={loadFailedText}
        errorMessage={errorMessage}
      />
      {status === 'ready' && isEmpty ? <EmptyState message={emptyMessage} /> : null}
    </>
  );
}

/** One wallet's fee-pull allowance line, exactly as served: the
 *  remaining and approved minor units, or the no-allowance line. */
export function AllowanceLine({ entry }: { entry: WalletRegistryEntry }) {
  const t = text.walletRegistry.wallet;
  return (
    <p className="text-sm text-muted">
      {entry.allowanceCapMinor === null || entry.allowanceCapMinor === undefined
        ? t.allowance.none
        : fill(t.allowance.line, {
            remaining: minor(entry.allowanceRemainingMinor),
            cap: minor(entry.allowanceCapMinor),
          })}
    </p>
  );
}

/** One wallet's head: its identifier line and its status and
 *  verification line, exactly as served. */
export function WalletHead({ entry }: { entry: WalletRegistryEntry }) {
  const t = text.walletRegistry.wallet;
  return (
    <>
      <LedgerRow label={entry.id}>
        {fill(t.line, {
          identifier: entry.identifier,
          currency: entry.currency,
          kindLabel: kindLabel(entry.kind),
        })}
      </LedgerRow>
      <p className="text-sm text-muted">
        {fill(t.statusLine, { status: entry.statusName, verification: entry.verificationLabel })}
      </p>
    </>
  );
}
