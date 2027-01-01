import { useState } from 'react';
import { ConfirmDialog, FormMessage, PageHead, Panel, useFormMessage } from '../components/ui';
import { CloudKeysIssueForm } from './cloud-keys-issue-form';
import { CloudKeysTable } from './cloud-keys-table';
import { fill, text } from '../config/text';
import { useOperatorKeys, useRevokeOperatorKey } from '../lib/api/hooks';
import type { OperatorKeyEntry } from '../lib/api/types';

// Scoped keys (story C2). The screen binds the deployed cloud
// Worker's operator-key routes (MCP-C2 port, admin_control.rs):
// GET /admin/operators/keys lists key metadata only — the Worker
// stores a SHA-256 hash of each key and serves no hash and no
// secret on the read — POST issues a key and returns its secret
// material exactly once (the issue panel below), and DELETE
// revokes by key id. Revoking asks through the shared confirm
// dialog, and a refusal from the cloud shows the cloud's own
// line — never a fake success.
export function CloudKeysPage() {
  const keysQ = useOperatorKeys();
  const revokeKey = useRevokeOperatorKey();
  const t = text.cloudKeys;
  const { msg, failed, reset, succeed, fail } = useFormMessage();
  const [confirmFor, setConfirmFor] = useState<OperatorKeyEntry | null>(null);

  const runRevoke = (key: OperatorKeyEntry) => {
    reset();
    revokeKey.mutate(
      { keyId: key.id },
      {
        onSuccess: (res) => succeed(fill(t.revoked, { keyId: res.keyId })),
        onError: (err) => fail(fill(t.actionFailed, { message: err.message })),
      },
    );
  };

  const tableStatus = keysQ.isLoading ? 'loading' : keysQ.isError ? 'error' : 'ready';

  return (
    <>
      <PageHead title={t.title} sub={t.sub} />
      <Panel title={t.title}>
        <CloudKeysTable
          t={t}
          status={tableStatus}
          errorMessage={keysQ.error?.message}
          keys={keysQ.data?.keys ?? []}
          busy={revokeKey.isPending}
          onRevoke={setConfirmFor}
        />
        <FormMessage msg={msg} failed={failed} />
      </Panel>
      <CloudKeysIssueForm />
      <ConfirmDialog
        open={confirmFor !== null}
        onOpenChange={(open) => {
          if (!open) setConfirmFor(null);
        }}
        title={t.confirm.title}
        body={confirmFor ? fill(t.confirm.body, { keyId: confirmFor.id }) : ''}
        confirmLabel={t.confirm.confirmLabel}
        cancelLabel={t.confirm.cancelLabel}
        danger
        action={{ mutation: revokeKey, labels: t.revokeAction }}
        onConfirm={() => {
          if (confirmFor) runRevoke(confirmFor);
        }}
      />
    </>
  );
}
