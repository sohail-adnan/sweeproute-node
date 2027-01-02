import { Badge, Button, LedgerRow } from '../components/ui';
import { fill, text } from '../config/text';
import type { AdminIdentityEntry } from '../lib/api/types';
import { CloudReadShell } from './cloud-read-shell';

type CloudIdentitiesText = typeof text.cloudIdentities;

// The admin identity table (C-AUTH Part 4): one row per managed
// identity — its name, who issued it, when, its expiry and its
// state — with rotate and revoke actions on identities that are
// not revoked. That is everything the cloud's identity list
// serves: metadata only, never a token and never a hash. An
// expired identity can still be rotated (rotation is the remedy
// for expiry) or revoked; a revoked identity offers no actions,
// because revocation is terminal. The read's three states
// (refusal, empty, loading) render through the shared cloud read
// shell, and each row's lines are composed before the row renders
// so the table body is a plain map over prepared rows.
interface IdentityRowView {
  identity: AdminIdentityEntry;
  stateLabel: string;
  stateTone: 'ok' | 'err' | 'pending';
  lines: string[];
}

function iso(unixSeconds: number): string {
  return new Date(unixSeconds * 1000).toISOString();
}

function rowView(
  t: CloudIdentitiesText,
  identity: AdminIdentityEntry,
  nowSeconds: number,
): IdentityRowView {
  const lines = [
    fill(t.createdLine, { at: iso(identity.createdAt) }),
    identity.expiresAt === null
      ? t.noExpiry
      : fill(t.expiresLine, { at: iso(identity.expiresAt) }),
  ];
  if (identity.revokedAt !== null) {
    lines.push(fill(t.revokedLine, { at: iso(identity.revokedAt) }));
    return { identity, stateLabel: t.state.revoked, stateTone: 'err', lines };
  }
  if (identity.expiresAt !== null && identity.expiresAt <= nowSeconds) {
    return { identity, stateLabel: t.state.expired, stateTone: 'pending', lines };
  }
  return { identity, stateLabel: t.state.active, stateTone: 'ok', lines };
}

export interface CloudIdentitiesTableProps {
  t: CloudIdentitiesText;
  status: 'loading' | 'error' | 'ready';
  errorMessage?: string;
  identities: AdminIdentityEntry[];
  nowSeconds: number;
  busy: boolean;
  onRotate: (identity: AdminIdentityEntry) => void;
  onRevoke: (identity: AdminIdentityEntry) => void;
}

function IdentityLedgerRow({
  t,
  view,
  busy,
  onRotate,
  onRevoke,
}: {
  t: CloudIdentitiesText;
  view: IdentityRowView;
  busy: boolean;
  onRotate: CloudIdentitiesTableProps['onRotate'];
  onRevoke: CloudIdentitiesTableProps['onRevoke'];
}) {
  const { identity, stateLabel, stateTone, lines } = view;
  return (
    <LedgerRow
      label={identity.id}
      sub={fill(t.createdByLine, { createdBy: identity.createdBy })}
    >
      {lines.map((line, index) => (
        <div key={`${identity.id}-line-${index}`} className="text-sm text-muted">
          {line}
        </div>
      ))}
      <Badge tone={stateTone}>{stateLabel}</Badge>{' '}
      {identity.revokedAt === null ? (
        <>
          <Button variant="ghost" disabled={busy} onClick={() => onRotate(identity)}>
            {t.rotate}
          </Button>{' '}
          <Button variant="danger" disabled={busy} onClick={() => onRevoke(identity)}>
            {t.revoke}
          </Button>
        </>
      ) : null}
    </LedgerRow>
  );
}

export function CloudIdentitiesTable(props: CloudIdentitiesTableProps) {
  const { t, identities, nowSeconds } = props;
  const rows = identities.map((identity) => rowView(t, identity, nowSeconds));
  const shellProps = {
    status: props.status,
    errorText: fill(t.loadFailed, { message: props.errorMessage ?? '' }),
    loadingLabel: t.loading,
    emptyMessage: t.empty,
    isEmpty: identities.length === 0,
  };
  return (
    <CloudReadShell {...shellProps}>
      <div>
        {rows.map((view) => (
          <IdentityLedgerRow
            key={view.identity.id}
            t={t}
            view={view}
            busy={props.busy}
            onRotate={props.onRotate}
            onRevoke={props.onRevoke}
          />
        ))}
      </div>
    </CloudReadShell>
  );
}
