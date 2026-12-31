import { useState, type FormEvent } from 'react';
import { Badge } from '../components/ui/badge';
import { Button } from '../components/ui/button';
import { EmptyState } from '../components/ui/empty-state';
import { FormField, Input } from '../components/ui/form-field';
import { LedgerRow } from '../components/ui/ledger-row';
import { PageHead } from '../components/ui/page-head';
import { Panel } from '../components/ui/panel';
import { fill, text } from '../config/text';
import { useClearRegionSwitch, useRegionSwitches, useSetRegionSwitch } from '../lib/api/hooks';
import { REGION_SWITCH_REGIONS } from '../lib/api/types';

// Region switches (story C3). The thirteen fiat rail regions for one
// operator, read from the deployed cloud Worker's
// GET /admin/region-switches and edited through its PUT (set a
// decision) and DELETE (clear a decision, back to undecided). A
// region the read does not list is undecided — shown as its own
// state, never as off. Every change takes effect only on the next
// signed config published for the operator; the page says so, and a
// refused change shows the cloud's own refusal line.
export function CloudRegionsPage() {
  const t = text.cloudRegions;
  const [operatorInput, setOperatorInput] = useState('');
  const [operatorId, setOperatorId] = useState('');
  const [msg, setMsg] = useState('');
  const [failed, setFailed] = useState(false);

  const switchesQ = useRegionSwitches(operatorId);
  const setSwitch = useSetRegionSwitch();
  const clearSwitch = useClearRegionSwitch();

  const decided = new Map((switchesQ.data?.switches ?? []).map((s) => [s.region, s.enabled]));

  const onLoad = (event: FormEvent) => {
    event.preventDefault();
    setMsg('');
    setFailed(false);
    setOperatorId(operatorInput.trim());
  };

  const run = <TBody,>(
    mutate: (
      body: TBody,
      opts: { onSuccess: () => void; onError: (err: Error) => void },
    ) => void,
    body: TBody,
    okMsg: string,
  ) => {
    setMsg('');
    setFailed(false);
    mutate(body, {
      onSuccess: () => setMsg(okMsg),
      onError: (err) => {
        setFailed(true);
        setMsg(fill(t.actionFailed, { message: err.message }));
      },
    });
  };

  const runSet = (region: string, enabled: boolean) =>
    run(setSwitch.mutate, { operatorId, region, enabled }, t.updated);

  const runClear = (region: string) => run(clearSwitch.mutate, { operatorId, region }, t.cleared);

  const busy = setSwitch.isPending || clearSwitch.isPending;

  return (
    <>
      <PageHead title={t.title} sub={t.sub} />
      <Panel>
        <form onSubmit={onLoad}>
          <FormField label={t.operatorLabel}>
            <Input
              name="operatorId"
              required
              placeholder={t.operatorPlaceholder}
              value={operatorInput}
              onChange={(e) => setOperatorInput(e.target.value)}
            />
          </FormField>
          <Button type="submit" variant="primary">
            {t.load}
          </Button>
        </form>
      </Panel>
      <Panel title={t.title}>
        {!operatorId ? (
          <EmptyState message={t.prompt} />
        ) : switchesQ.isLoading ? (
          <p className="text-muted">{t.loading}</p>
        ) : switchesQ.isError ? (
          <p role="alert" className="font-bold text-danger">
            {fill(t.loadFailed, { message: switchesQ.error.message })}
          </p>
        ) : (
          <div>
            {REGION_SWITCH_REGIONS.map((region) => {
              const value = decided.get(region);
              return (
                <LedgerRow key={region} label={region}>
                  {value === undefined ? (
                    <Badge tone="pending">{t.undecided}</Badge>
                  ) : (
                    <Badge tone={value ? 'ok' : 'err'}>{value ? t.on : t.off}</Badge>
                  )}
                  {value !== true ? (
                    <Button disabled={busy} onClick={() => runSet(region, true)}>
                      {t.turnOn}
                    </Button>
                  ) : null}
                  {value !== false ? (
                    <Button disabled={busy} onClick={() => runSet(region, false)}>
                      {t.turnOff}
                    </Button>
                  ) : null}
                  {value !== undefined ? (
                    <Button disabled={busy} onClick={() => runClear(region)}>
                      {t.clear}
                    </Button>
                  ) : null}
                </LedgerRow>
              );
            })}
          </div>
        )}
        {msg ? (
          <p role={failed ? 'alert' : 'status'} className={failed ? 'mt-3 font-bold text-danger' : 'mt-3'}>
            {msg}
          </p>
        ) : null}
      </Panel>
    </>
  );
}
