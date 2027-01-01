import { Badge, Button, EmptyState, LedgerRow, SkeletonHandoff } from '../components/ui';
import { fill, text } from '../config/text';
import type { OperatorKeyEntry } from '../lib/api/types';

type CloudKeysText = typeof text.cloudKeys;

// The scoped key table (story C2): one row per issued key — its id,
// its operator, the scopes it carries and whether it is revoked —
// with the revoke action on keys still active. That is everything
// the cloud's key list serves: metadata only, never key material
// and never a hash. The page owns the query and the mutation; this
// component renders the read's state and reports a revoke choice
// back through onRevoke. While the read is in flight the rows hand
// off through the shared skeleton (micro-interaction 1: skeleton
// crossfade over the handoff duration token); a refused read shows the cloud's own message
// inside the screen's failure line.
export interface CloudKeysTableProps {
  t: CloudKeysText;
  status: 'loading' | 'error' | 'ready';
  errorMessage?: string;
  keys: OperatorKeyEntry[];
  busy: boolean;
  onRevoke: (key: OperatorKeyEntry) => void;
}

export function CloudKeysTable({ t, status, errorMessage, keys, busy, onRevoke }: CloudKeysTableProps) {
  if (status === 'error') {
    return (
      <p role="alert" className="font-bold text-danger">
        {fill(t.loadFailed, { message: errorMessage ?? '' })}
      </p>
    );
  }
  if (status === 'ready' && keys.length === 0) {
    return <EmptyState message={t.empty} />;
  }
  return (
    <SkeletonHandoff loading={status === 'loading'} loadingLabel={t.loading} rows={3}>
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
    </SkeletonHandoff>
  );
}
