import { useState, type FormEvent } from 'react';
import { MutationButton } from '../components/ui/button';
import { ConfirmDialog } from '../components/ui/confirm-dialog';
import { FormField, Select, TextInputField } from '../components/ui/form-field';
import { FormMessage, useFormMessage } from '../components/ui/form-message';
import { OperatorIdField } from '../components/ui/operator-id-field';
import { PlannedFormScreen } from '../components/ui/planned-form-screen';
import { fill, text } from '../config/text';
import { useRevokeLicence } from '../lib/api/hooks';

// Licence (story C3). The deployed cloud Worker exposes exactly one
// licence route — POST /admin/licence/revoke — and no licence read
// route, so the state panel says that plainly instead of showing a
// state this session cannot read. The revoke form collects the
// route's own fields (operator, mode, grace days), confirms through
// the shared confirm dialog, stamps revokedAt at submit time, and
// shows the Worker's answer — including a refusal — exactly as it
// comes back.
export function CloudLicencePage() {
  const t = text.cloudLicence;
  const revoke = useRevokeLicence();
  const [operatorId, setOperatorId] = useState('');
  const [mode, setMode] = useState<'immediate' | 'grace'>('immediate');
  const [graceDays, setGraceDays] = useState('7');
  const [confirming, setConfirming] = useState(false);
  const { msg, failed, reset, succeed, fail } = useFormMessage();

  const onSubmit = (event: FormEvent) => {
    event.preventDefault();
    reset();
    setConfirming(true);
  };

  const runRevoke = () => {
    revoke.mutate(
      {
        operatorId: operatorId.trim(),
        revokedAt: Math.floor(Date.now() / 1000),
        revocationMode: mode,
        revocationGraceDays: mode === 'grace' ? Number(graceDays) : 0,
        confirm: true,
      },
      {
        onSuccess: (res) =>
          succeed(
            fill(t.revoked, {
              operatorId: res.operatorId,
              effectiveAt: new Date(res.revocationEffectiveAt * 1000).toISOString(),
              epoch: res.epoch,
            }),
          ),
        onError: (err) => fail(fill(t.revokeFailed, { message: err.message })),
      },
    );
  };

  return (
    <>
      <PlannedFormScreen
        title={t.title}
        sub={t.sub}
        viewTitle={t.view.title}
        viewLine={t.view.planned}
        panelTitle={t.revokeTitle}
        panelSub={t.revokeSub}
        onSubmit={onSubmit}
      >
        <OperatorIdField
          label={t.operatorLabel}
          placeholder={t.operatorPlaceholder}
          value={operatorId}
          onChange={setOperatorId}
        />
        <FormField label={t.mode.label}>
          <Select
            name="revocationMode"
            value={mode}
            onChange={(e) => setMode(e.target.value as 'immediate' | 'grace')}
          >
            <option value="immediate">{t.mode.immediate}</option>
            <option value="grace">{t.mode.grace}</option>
          </Select>
        </FormField>
        {mode === 'grace' ? (
          <TextInputField
            label={t.graceLabel}
            name="revocationGraceDays"
            inputMode="numeric"
            required
            min={1}
            max={90}
            type="number"
            value={graceDays}
            onChange={(e) => setGraceDays(e.target.value)}
          />
        ) : null}
        <MutationButton
          type="submit"
          variant="danger"
        mutation={revoke}
        labels={t.revokeAction}>
          {t.revoke}
        </MutationButton>
        <FormMessage msg={msg} failed={failed} />
      </PlannedFormScreen>
      <ConfirmDialog
        title={t.confirm.title}
        body={t.confirm.body}
        confirmLabel={t.confirm.confirmLabel}
        cancelLabel={t.confirm.cancelLabel}
        danger
        action={{ mutation: revoke, labels: t.revokeAction }}
        open={confirming}
        onOpenChange={setConfirming}
        onConfirm={runRevoke}
      />
    </>
  );
}
