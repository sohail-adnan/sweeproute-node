import type { ReactNode } from 'react';
import { EmptyState, SkeletonHandoff } from '../components/ui';

// The read shell shared by the cloud metadata tables (scoped
// keys, admin identities): the three states every cloud list
// read passes through, in one home — a refused read shows the
// caller-filled failure line as an alert, an empty ready read
// shows the caller's empty state, and an in-flight read hands
// its rows off through the shared skeleton (micro-interaction 1:
// skeleton crossfade over the handoff duration token). Screens
// whose read has a different shape (the secret status table's
// ReadState, the audit log) keep their own shells; this one is
// only for the screens that would otherwise copy it.
export interface CloudReadShellProps {
  status: 'loading' | 'error' | 'ready';
  errorText?: string;
  loadingLabel: string;
  emptyMessage: string;
  isEmpty: boolean;
  children: ReactNode;
}

export function CloudReadShell({
  status,
  errorText,
  loadingLabel,
  emptyMessage,
  isEmpty,
  children,
}: CloudReadShellProps) {
  if (status === 'error') {
    return (
      <p role="alert" className="font-bold text-danger">
        {errorText}
      </p>
    );
  }
  if (status === 'ready' && isEmpty) {
    return <EmptyState message={emptyMessage} />;
  }
  return (
    <SkeletonHandoff loading={status === 'loading'} loadingLabel={loadingLabel} rows={3}>
      {children}
    </SkeletonHandoff>
  );
}

// The shown-once panel shared by every cloud screen that mints a
// credential (scoped keys, admin identities): the value appears
// once, in the panel that created it, under its title and the
// plain statement that the cloud kept only a hash and can never
// show it again. The value is rendered exactly once here; a
// screen must never also write it to a list, a message or storage.
export interface CloudShownOncePanelProps {
  title: string;
  value: string;
  note: string;
}

export function CloudShownOncePanel({ title, value, note }: CloudShownOncePanelProps) {
  return (
    <div role="status" className="mt-3">
      <p>
        <strong>{title}</strong>
      </p>
      <p className="wrap-anywhere">{value}</p>
      <p className="text-sm text-muted">{note}</p>
    </div>
  );
}
