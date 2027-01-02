import { Badge, Button, LedgerRow } from '../components/ui';
import { fill, text } from '../config/text';
import type { OperatorKeyEntry } from '../lib/api/types';
import { CloudReadShell } from './cloud-read-shell';

type CloudKeysText = typeof text.cloudKeys;

// The scoped key table (story C2): one row per issued key — its id,
// its operator, the scopes it carries and whether it is revoked —
// with the revoke action on keys still active. That is everything
// the cloud's key list serves: metadata only, never key material
// and never a hash. The page owns the query and the mutation; this
// component renders the rows and reports a revoke choice back
// through onRevoke. The read's three states (refusal, empty,
// loading) render through the shared cloud read shell.
export interface CloudKeysTableProps {
  t: CloudKeysText;
  status: 'loading' | 'error' | 'ready';
  errorMessage?: string;
  keys: OperatorKeyEntry[];
  busy: boolean;
  onRevoke: (key: OperatorKeyEntry) => void;
}

export function CloudKeysTable({ t, status, errorMessage, keys, busy, onRevoke }: CloudKeysTableProps) {
  return (
    <CloudReadShell
      status={status}
      errorText={fill(t.loadFailed, { message: errorMessage ?? '' })}
      loadingLabel={t.loading}
      emptyMessage={t.empty}
      isEmpty={keys.length === 0}
    >
      <div>
        {keys.map((key) => (
          <LedgerRow
            key={key.id}
            label={key.id}
            sub={fill(t.operatorLine, { operatorName: key.operatorName })}
          >
            <div className="text-sm text-muted">{key.scopes.join(', ')}</div>
            {key.revoked ? (
              <Badge tone="err">{t.state.revoked}</Badge>
            ) : (
              <>
                <Badge tone="ok">{t.state.active}</Badge>{' '}
                <Button variant="danger" disabled={busy} onClick={() => onRevoke(key)}>
                  {t.revoke}
                </Button>
              </>
            )}
          </LedgerRow>
        ))}
      </div>
    </CloudReadShell>
  );
}
