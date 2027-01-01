import { useState } from 'react';
import { Button, MutationButton } from '../components/ui/button';
import { FormField, Input } from '../components/ui/form-field';
import { Panel } from '../components/ui/panel';
import { fill, text } from '../config/text';
import { remotePatchActionPath, useIntegrationPost, useRemotePatches } from '../lib/api/hooks';
import { OptionSelect, specsFrom } from './form-shared';
import type {
  KillSwitchRequest,
  KillSwitchResponse,
  PatchActionResponse,
  PatchTotpRequest,
  RemotePatchOfferRequest,
  RemotePatchOfferResponse,
  RemotePatchRow,
} from '../lib/api/types';
import {
  MutationResult,
  QuerySectionState,
  ResultLine,
  RowShell,
  SpecPostForm,
  useFieldValues,
} from './integrations-shared';

// The remote-patch section of the Integrations console
// (story N6): the patch book the node serves — every patch with
// its served status, the current version and checksum, and the
// kill-switch state — plus the offer form and the guarded
// actions. Approve, reject, apply, roll back and the kill
// switch each carry the operator's one-time code; the node
// verifies it before the book is touched, and while the kill
// switch is engaged every apply is refused. Statuses render
// exactly as served: an offered patch is not approved, and an
// approved patch is not applied, until the node says so.

type PatchAction = 'approve' | 'reject' | 'apply' | 'rollback';

function PatchRowView({
  patch,
  totpCode,
  onResult,
}: {
  patch: RemotePatchRow;
  totpCode: string;
  onResult: (message: string) => void;
}) {
  const t = text.integrations.remotePatch;
  const post = useIntegrationPost<PatchActionResponse, PatchTotpRequest>();
  const actions: { kind: PatchAction; label: string }[] = [
    { kind: 'approve', label: t.approve },
    { kind: 'reject', label: t.reject },
    { kind: 'apply', label: t.apply },
    { kind: 'rollback', label: t.rollback },
  ];
  return (
    <RowShell label={fill(t.patchLine, { version: patch.version, status: patch.status })} right={patch.id}>
      {actions.map((action) => (
        <Button
          key={action.kind}
          type="button"
          onClick={() =>
            post.mutate(
              { path: remotePatchActionPath(patch.id, action.kind), body: { totpCode } },
              {
                onSuccess: (res) => onResult(fill(t.actionResult, { id: res.id, status: res.status })),
                onError: (err) => onResult(fill(text.integrations.actionFailed, { message: err.message })),
              },
            )
          }
        >
          {action.label}
        </Button>
      ))}
    </RowShell>
  );
}

export function RemotePatchSection() {
  const t = text.integrations.remotePatch;
  const listQ = useRemotePatches();
  const offerFields = useFieldValues();
  const offer = useIntegrationPost<RemotePatchOfferResponse, RemotePatchOfferRequest>();
  const kill = useIntegrationPost<KillSwitchResponse, KillSwitchRequest>();
  const [totpCode, setTotpCode] = useState('');
  const [resultMsg, setResultMsg] = useState('');
  const [killEngaged, setKillEngaged] = useState('true');
  const killOptions = [
    { value: 'true', label: t.killEngageOption },
    { value: 'false', label: t.killReleaseOption },
  ];

  const patches = listQ.data?.patches ?? [];
  const offerSpecs = specsFrom([
    ['version', t.versionField],
    ['checksum', t.checksumField],
    ['signature', t.signatureField],
    ['payload', t.payloadField, { kind: 'textarea', rows: 4 }],
    ['defectFingerprint', t.defectField, { optional: true }],
  ]);

  return (
    <Panel title={t.panelTitle} sub={t.panelSub}>
      <h3>{t.listTitle}</h3>
      <QuerySectionState query={listQ} isEmpty={patches.length === 0} emptyMessage={t.listEmpty} />
      {listQ.data ? (
        <>
          <p className="text-sm">
            {fill(t.currentVersion, { version: listQ.data.currentVersion ?? t.notSet })}
          </p>
          <p className="text-sm text-muted">
            {fill(t.currentChecksum, { checksum: listQ.data.currentChecksum ?? t.notSet })}
          </p>
          <p className="text-sm font-bold">{listQ.data.killSwitchEngaged ? t.killEngaged : t.killReleased}</p>
        </>
      ) : null}
      <FormField label={t.totpField.label}>
        <Input
          aria-label={t.totpField.label}
          value={totpCode}
          onChange={(e) => setTotpCode(e.target.value)}
        />
      </FormField>
      {patches.map((patch) => (
        <PatchRowView key={patch.id} patch={patch} totpCode={totpCode} onResult={setResultMsg} />
      ))}
      <ResultLine message={resultMsg} />

      <SpecPostForm
        title={t.offerTitle}
        note={t.offerNote}
        specs={offerSpecs}
        fields={offerFields}
        submitLabel={t.offerSubmit}
        mutation={offer}
        path="/api/remote-patches"
      >
        {offer.data ? (
          <p className="text-sm">{fill(t.actionResult, { id: offer.data.id, status: offer.data.status })}</p>
        ) : null}
      </SpecPostForm>

      <h3>{t.killTitle}</h3>
      <form
        onSubmit={(event) => {
          event.preventDefault();
          kill.mutate({
            path: '/api/remote-patches/kill-switch',
            body: { totpCode, engaged: killEngaged === 'true' },
          });
        }}
      >
        <OptionSelect label={t.killStateLabel} value={killEngaged} onChange={setKillEngaged} options={killOptions} />
        <MutationButton
          type="submit"
        mutation={kill}
        labels={t.killAction}>
          {t.killSubmit}
        </MutationButton>
      </form>
      <MutationResult isError={kill.isError} errorMessage={kill.error?.message} hasData={Boolean(kill.data)}>
        {kill.data ? (
          <p className="text-sm">{kill.data.killSwitchEngaged ? t.killEngaged : t.killReleased}</p>
        ) : null}
      </MutationResult>
    </Panel>
  );
}
