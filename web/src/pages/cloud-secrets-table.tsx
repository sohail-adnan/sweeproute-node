import { Badge, type BadgeTone } from '../components/ui/badge';
import { EmptyState } from '../components/ui/empty-state';
import { LedgerRow } from '../components/ui/ledger-row';
import { ReadState } from '../components/ui/read-state';
import { fill, text } from '../config/text';
import type { CredentialHealthEntry, CredentialHealthStatus } from '../lib/api/types';

type CloudSecretsText = typeof text.cloudSecrets;

const STATE_TONES: Record<CredentialHealthStatus, BadgeTone> = {
  ok: 'ok',
  expiring: 'pending',
  expired: 'err',
  missing: 'err',
};

// The secret status table (story C6): one row per reported secret —
// its name, its operator, its health state, its expiry and its last
// report time. That is everything the cloud's credential-health
// route serves and everything this screen shows. The wire rows also
// carry a fingerprint of each secret; the screen's view model is
// built field by field from the typed entry, so a fingerprint — or
// any value-shaped field a future payload might add — has no path
// to the page.
export interface CloudSecretsTableProps {
  t: CloudSecretsText;
  status: 'loading' | 'error' | 'ready';
  errorMessage?: string;
  entries: CredentialHealthEntry[];
}

function stateLabel(t: CloudSecretsText, status: CredentialHealthStatus): string {
  return t.state[status] ?? t.state.unknown;
}

export function CloudSecretsTable({ t, status, errorMessage, entries }: CloudSecretsTableProps) {
  if (status === 'loading' || status === 'error') {
    return <ReadState status={status} loadingText={t.loading} loadFailedText={t.loadFailed} errorMessage={errorMessage} />;
  }
  if (entries.length === 0) {
    return <EmptyState message={t.empty} />;
  }
  return (
    <div>
      {entries.map((entry) => (
        <LedgerRow
          key={entry.operatorId + ':' + entry.name}
          label={entry.name}
          sub={fill(t.operatorLine, { operatorName: entry.operatorName })}
        >
          <Badge tone={STATE_TONES[entry.status] ?? 'neutral'}>{stateLabel(t, entry.status)}</Badge>
          <div className="text-sm text-muted">
            {entry.expiresAt === null
              ? t.noExpiry
              : fill(t.expiresLine, { at: new Date(entry.expiresAt * 1000).toISOString() })}
          </div>
          <div className="text-sm text-muted">
            {fill(t.reportedLine, { at: new Date(entry.reportedAt * 1000).toISOString() })}
          </div>
        </LedgerRow>
      ))}
    </div>
  );
}
