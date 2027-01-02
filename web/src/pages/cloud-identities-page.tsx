import { ApiError } from '../lib/api/client';
import {
  useAdminIdentities,
  useRevokeAdminIdentity,
  useRotateAdminIdentity,
} from '../lib/api/hooks';
import type { AdminIdentityEntry } from '../lib/api/types';
import { useState } from 'react';
import { ConfirmDialog, FormMessage, PageHead, Panel, useFormMessage } from '../components/ui';
import { fill, text } from '../config/text';
import { CloudIdentitiesIssueForm } from './cloud-identities-issue-form';
import { CloudIdentitiesTable } from './cloud-identities-table';
import { CloudShownOncePanel } from './cloud-read-shell';

// Admin identities (C-AUTH Part 4). The screen binds the deployed
// cloud Worker's managed identity routes: GET /admin/identities
// lists identity metadata only — the Worker stores a SHA-256 hash
// of each token and serves no hash and no token on the read —
// POST issues an identity and returns its token exactly once (the
// issue panel below), POST /admin/identities/rotate replaces a
// token (the old one stops working at once) and returns the new
// token exactly once (the rotation panel in the list panel), and
// DELETE revokes by identity id. Both destructive actions ask
// through the one shared confirm dialog, whose wording follows
// the pending action. The writes are named-admin only on the
// Worker: a 403 from a write is a policy denial, and the screen
// renders its not-permitted note and leaves the session alive
// (the C-AUTH Part 2 session rule) — never a fake success.
/** The slice of a write mutation the confirm dialog reads (its
 *  own action contract): pending and success flags only, so the
 *  rotate and revoke mutations share the one pending state. */
type WriteMutation = { isPending: boolean; isSuccess: boolean };

type PendingAction = {
  kind: 'rotate' | 'revoke';
  identity: AdminIdentityEntry;
  mutation: WriteMutation;
} | null;

function IdentityActionDialog({
  pending,
  onClose,
  onConfirm,
}: {
  pending: NonNullable<PendingAction>;
  onClose: () => void;
  onConfirm: () => void;
}) {
  const t = text.cloudIdentities;
  const confirmText = pending.kind === 'rotate' ? t.rotateConfirm : t.revokeConfirm;
  return (
    <ConfirmDialog
      open
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
      title={confirmText.title}
      body={fill(confirmText.body, { id: pending.identity.id })}
      confirmLabel={confirmText.confirmLabel}
      cancelLabel={confirmText.cancelLabel}
      danger
      action={{
        mutation: pending.mutation,
        labels: pending.kind === 'rotate' ? t.rotateAction : t.revokeAction,
      }}
      onConfirm={onConfirm}
    />
  );
}

export function CloudIdentitiesPage() {
  const identitiesQ = useAdminIdentities();
  const rotateIdentity = useRotateAdminIdentity();
  const revokeIdentity = useRevokeAdminIdentity();
  const t = text.cloudIdentities;
  const { msg, failed, reset, succeed, fail } = useFormMessage();
  const [pending, setPending] = useState<PendingAction>(null);
  const [rotated, setRotated] = useState<{ id: string; token: string } | null>(null);

  const failWrite = (err: Error) =>
    fail(
      err instanceof ApiError && err.status === 403
        ? t.notPermitted
        : fill(t.actionFailed, { message: err.message }),
    );

  const ask = (kind: 'rotate' | 'revoke', identity: AdminIdentityEntry) =>
    setPending({
      kind,
      identity,
      mutation: kind === 'rotate' ? rotateIdentity : revokeIdentity,
    });

  const runPending = () => {
    if (!pending) return;
    const { kind, identity } = pending;
    reset();
    setRotated(null);
    if (kind === 'rotate') {
      rotateIdentity.mutate(
        { id: identity.id },
        {
          onSuccess: (res) => {
            setRotated({ id: res.id, token: res.token });
            succeed(fill(t.rotated, { id: res.id }));
          },
          onError: failWrite,
        },
      );
    } else {
      revokeIdentity.mutate(
        { id: identity.id },
        {
          onSuccess: (res) => succeed(fill(t.revoked, { id: res.id })),
          onError: failWrite,
        },
      );
    }
  };

  return (
    <>
      <PageHead title={t.title} sub={t.sub} />
      <Panel title={t.title}>
        <CloudIdentitiesTable
          t={t}
          status={identitiesQ.isLoading ? 'loading' : identitiesQ.isError ? 'error' : 'ready'}
          errorMessage={identitiesQ.error?.message}
          identities={identitiesQ.data?.identities ?? []}
          nowSeconds={Math.floor(Date.now() / 1000)}
          busy={rotateIdentity.isPending || revokeIdentity.isPending}
          onRotate={(identity) => ask('rotate', identity)}
          onRevoke={(identity) => ask('revoke', identity)}
        />
        <FormMessage msg={msg} failed={failed} />
        {rotated !== null ? (
          <CloudShownOncePanel
            title={fill(t.tokenTitle, { id: rotated.id })}
            value={rotated.token}
            note={t.tokenNote}
          />
        ) : null}
      </Panel>
      <CloudIdentitiesIssueForm />
      {pending !== null ? (
        <IdentityActionDialog
          pending={pending}
          onClose={() => setPending(null)}
          onConfirm={runPending}
        />
      ) : null}
    </>
  );
}
