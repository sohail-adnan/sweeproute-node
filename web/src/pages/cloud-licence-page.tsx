import { useState, type FormEvent } from 'react';
import { Button } from '../components/ui/button';
import { ConfirmDialog } from '../components/ui/confirm-dialog';
import { FormField, Input, Select } from '../components/ui/form-field';
import { PageHead } from '../components/ui/page-head';
import { Panel } from '../components/ui/panel';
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
  const [msg, setMsg] = useState('');
  const [failed, setFailed] = useState(false);

  const onSubmit = (event: FormEvent) => {
    event.preventDefault();
    setMsg('');
    setFailed(false);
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
          setMsg(
            fill(t.revoked, {
              operatorId: res.operatorId,
              effectiveAt: new Date(res.revocationEffectiveAt * 1000).toISOString(),
              epoch: res.epoch,
            }),
          ),
        onError: (err) => {
          setFailed(true);
          setMsg(fill(t.revokeFailed, { message: err.message }));
        },
      },
    );
  };

  return (
    <>
      <PageHead title={t.title} sub={t.sub} />
      <Panel title={t.viewTitle}>
        <p className="text-muted">{t.viewPlanned}</p>
      </Panel>
      <Panel title={t.revokeTitle} sub={t.revokeSub}>
        <form onSubmit={onSubmit}>
          <FormField label={t.operatorLabel}>
            <Input
              name="operatorId"
              required
              placeholder={t.operatorPlaceholder}
              value={operatorId}
              onChange={(e) => setOperatorId(e.target.value)}
            />
          </FormField>
          <FormField label={t.modeLabel}>
            <Select
              name="revocationMode"
              value={mode}
              onChange={(e) => setMode(e.target.value as 'immediate' | 'grace')}
            >
              <option value="immediate">{t.modeImmediate}</option>
              <option value="grace">{t.modeGrace}</option>
            </Select>
          </FormField>
          {mode === 'grace' ? (
            <FormField label={t.graceLabel}>
              <Input
                name="revocationGraceDays"
                inputMode="numeric"
                required
                min={1}
                max={90}
                type="number"
                value={graceDays}
                onChange={(e) => setGraceDays(e.target.value)}
              />
            </FormField>
          ) : null}
          <Button type="submit" variant="danger" disabled={revoke.isPending}>
            {t.revoke}
          </Button>
          {msg ? (
            <p role={failed ? 'alert' : 'status'} className={failed ? 'mt-3 font-bold text-danger' : 'mt-3'}>
              {msg}
            </p>
          ) : null}
        </form>
      </Panel>
      <ConfirmDialog
        open={confirming}
        onOpenChange={setConfirming}
        title={t.confirmTitle}
        body={t.confirmBody}
        confirmLabel={t.confirmLabel}
        cancelLabel={t.cancelLabel}
        danger
        onConfirm={runRevoke}
      />
    </>
  );
}
