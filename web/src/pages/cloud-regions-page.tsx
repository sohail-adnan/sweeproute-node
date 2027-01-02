import { fill, text } from '../config/text';
import { ApiError } from '../lib/api/client';
import { useClearRegionSwitch, useRegionSwitches, useSetRegionSwitch } from '../lib/api/hooks';
import { CloudRegionsTable } from './cloud-regions-table';
import { useMemo, useState, type FormEvent } from 'react';
import { Button } from '../components/ui/button';
import { FormMessage, useFormMessage } from '../components/ui/form-message';
import { OperatorIdField } from '../components/ui/operator-id-field';
import { PageHead } from '../components/ui/page-head';
import { Panel } from '../components/ui/panel';

// Region switches (story C3). The thirteen fiat rail regions for one
// operator, read from the deployed cloud Worker's
// GET /admin/region-switches and edited through its PUT (set a
// decision) and DELETE (clear a decision, back to undecided). A
// region the read does not list is undecided — shown as its own
// state, never as off. Every change takes effect only on the next
// signed config published for that operator; the page says so, and a
// refused change shows the cloud's own refusal line.
export function CloudRegionsPage() {
  const t = text.cloudRegions;
  const [operatorInput, setOperatorInput] = useState('');
  const [operatorId, setOperatorId] = useState('');
  const [lastAction, setLastAction] = useState('');
  const { msg, failed, reset, succeed, fail } = useFormMessage();

  const switchesQ = useRegionSwitches(operatorId);
  const setSwitch = useSetRegionSwitch();
  const clearSwitch = useClearRegionSwitch();

  const decided = useMemo(
    () => new Map((switchesQ.data?.switches ?? []).map((s) => [s.region, s.enabled])),
    [switchesQ.data],
  );

  const onLoad = (event: FormEvent) => {
    event.preventDefault();
    reset();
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
    reset();
    mutate(body, {
      onSuccess: () => succeed(okMsg),
      onError: (err) => fail(fill(t.actionFailed, { message: err.message })),
    });
  };

  const runSet = (region: string, enabled: boolean) => {
    setLastAction(`${region}:${enabled ? 'on' : 'off'}`);
    run(setSwitch.mutate, { operatorId, region, enabled }, t.updated);
  };

  const runClear = (region: string) => {
    setLastAction(`${region}:clear`);
    run(clearSwitch.mutate, { operatorId, region }, t.cleared);
  };

  const busy = setSwitch.isPending || clearSwitch.isPending;
  const actionSucceeded = setSwitch.isSuccess || clearSwitch.isSuccess;

  // C-AUTH Part 2 (cloud issue 246): a 403 from the read is a policy
  // denial with its own not-permitted state; any other failure is a
  // load error. Neither ends the session (see the API client rule).
  const denied = switchesQ.error instanceof ApiError && switchesQ.error.status === 403;
  const tableStatus = !operatorId
    ? 'prompt'
    : switchesQ.isLoading
      ? 'loading'
      : denied
        ? 'denied'
        : switchesQ.isError
          ? 'error'
          : 'ready';

  return (
    <>
      <PageHead title={t.title} sub={t.sub} />
      <Panel>
        <form onSubmit={onLoad}>
          <OperatorIdField
            label={t.operatorLabel}
            placeholder={t.operatorPlaceholder}
            value={operatorInput}
            onChange={setOperatorInput}
          />
          <Button type="submit" variant="primary">
            {t.load}
          </Button>
        </form>
      </Panel>
      <Panel title={t.title}>
        <CloudRegionsTable
          t={t}
          status={tableStatus}
          errorMessage={switchesQ.error?.message}
          decided={decided}
          pendingKey={busy ? lastAction : ''}
          successKey={actionSucceeded ? lastAction : ''}
          onSet={runSet}
          onClear={runClear}
        />
        <FormMessage msg={msg} failed={failed} />
      </Panel>
    </>
  );
}
