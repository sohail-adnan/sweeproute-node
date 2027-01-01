import { useRef, useState, type FormEvent } from 'react';
import {
  ActionButton,
  Badge,
  DataTable,
  EmptyState,
  FormField,
  Input,
  LedgerRow,
  PermissionHandoff,
  QueryHandoff,
  SelectField,
  TextInputField,
} from '../components/ui';
import { hasNavPermission, pageById } from '../config/nav';
import { fill, text } from '../config/text';
import { ListPage } from '../layouts/list-page';
import {
  useAnalyticsFunnel,
  useBlacklistStatus,
  useLiveEvents,
  usePauseBlacklist,
  useRbacMe,
  useResumeBlacklist,
} from '../lib/api/hooks';
import { MutedLine } from './form-shared';
import { CollectorSection, riskPermissionState, RiskOperationsPanel } from './risk-operations-sections';

// Risk and operations (story N8): the blacklist monitor, the
// analytics funnel with its live events feed and the platform
// collector Safe proposal. Off-ramp oversight stays with
// Conversions and unified checkout creation stays with Fiat rails.
// Each panel renders served states only: the
// blacklist panel shows the monitor's stored states and the
// active pauses with the pause and resume actions behind the
// node's own blacklist gate; the funnel shows the node's own
// counts and rates; the live feed shows the messages the
// events socket serves; and the sections below (off-ramp,
// collector, unified checkout) show their answers exactly as
// served. No panel works out a fee, a rate or a permission.

export function RiskOperationsPage() {
  const page = pageById('risk-operations');
  const meQ = useRbacMe();
  const permissions = meQ.data?.permissions;
  const canReadBlacklist = meQ.isSuccess && hasNavPermission(permissions, page.permission);
  const canUpdateBlacklist = meQ.isSuccess && hasNavPermission(permissions, { resource: 'blacklist', action: 'update' });
  const canReadCollector = meQ.isSuccess && hasNavPermission(permissions, { resource: 'collector', action: 'read' });

  return (
    <ListPage title={page.title} sub={page.sub}>
      <MutedLine>{text.riskOperations.head.intro}</MutedLine>
      {meQ.isError ? <p role="alert">{fill(text.riskOperations.head.loadFailed, { message: meQ.error.message })}</p> : null}
      <BlacklistSection
        canRead={canReadBlacklist}
        canUpdate={canUpdateBlacklist}
        permissionPending={meQ.isLoading}
        permissionError={meQ.isError}
      />
      <FunnelSection />
      <LiveEventsSection />
      <CollectorSection
        canRead={canReadCollector}
        permissionPending={meQ.isLoading}
        permissionError={meQ.isError}
      />
    </ListPage>
  );
}

export interface PermissionProps {
  permissionPending: boolean;
  permissionError: boolean;
}

function BlacklistSection({
  canRead,
  canUpdate,
  permissionPending,
  permissionError,
}: PermissionProps & { canRead: boolean; canUpdate: boolean }) {
  const t = text.riskOperations.blacklist;
  const head = text.riskOperations.head;
  const statusQ = useBlacklistStatus(canRead);
  const pause = usePauseBlacklist();
  const resume = useResumeBlacklist();
  const [chainId, setChainId] = useState('');
  const [scopeKind, setScopeKind] = useState<string>(t.scopeField.options[0].value);
  const action = useRef<'pause' | 'resume'>('pause');
  const [scopeId, setScopeId] = useState('');
  const [reason, setReason] = useState('');
  const [result, setResult] = useState('');
  const [completedAction, setCompletedAction] = useState<'pause' | 'resume' | null>(null);

  const body = () => {
    const base: { chainId: number; scopeKind: string; scopeId?: string; reason?: string } = {
      chainId: Number(chainId),
      scopeKind,
    };
    if (scopeId.trim()) base.scopeId = scopeId.trim();
    if (reason.trim()) base.reason = reason.trim();
    return base;
  };

  const onAction = (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    setResult('');
    setCompletedAction(null);
    if (action.current === 'resume') {
      resume.mutate(body(), {
        onSuccess: (res) => {
          setCompletedAction('resume');
          setResult(fill(t.resumedResult, { chainId: res.chainId, scopeKind: res.scopeKind, lifted: res.lifted ?? 0 }));
        },
        onError: (err) => setResult(fill(head.actionFailed, { message: err.message })),
      });
      return;
    }
    pause.mutate(body(), {
      onSuccess: (res) => {
        setCompletedAction('pause');
        setResult(fill(t.pausedResult, { chainId: res.chainId, scopeKind: res.scopeKind }));
      },
      onError: (err) => setResult(fill(head.actionFailed, { message: err.message })),
    });
  };

  const states = statusQ.data?.states ?? [];
  const pauses = statusQ.data?.pauses ?? [];

  return (
    <RiskOperationsPanel copy={t}>
      <PermissionHandoff {...riskPermissionState(permissionPending, canRead, permissionError, t.noReadPermission, 2)}>
        <>
          <QueryHandoff
            query={statusQ}
            loadFailedText={head.loadFailed}
            loadingLabel={text.common.loading}
            rows={3}
          >
            {statusQ.data ? (
              <>
                <h3>{t.statesTitle}</h3>
                <div className="wrap-anywhere">
                  <DataTable
                    columns={[
                      { key: 'address', header: t.addressHeading, render: (row) => row.address },
                      {
                        key: 'state',
                        header: t.statusHeading,
                        render: (row) => (
                          <Badge tone={row.blacklisted ? 'err' : 'ok'}>
                            {row.blacklisted ? t.blacklisted : t.clear}
                          </Badge>
                        ),
                      },
                      {
                        key: 'scope',
                        header: t.detailHeading,
                        render: (row) => fill(t.pauseLine, {
                          chainId: row.chainId,
                          scopeKind: row.targetKind,
                          reason: row.tokenAddress,
                        }),
                      },
                      {
                        key: 'checked',
                        header: t.checkedHeading,
                        render: (row) => row.lastCheckedBlock === null ? t.unchecked : String(row.lastCheckedBlock),
                      },
                    ]}
                    rows={states}
                    rowKey={(row) => row.address + '-' + row.chainId}
                    empty={<EmptyState message={t.statesEmpty} />}
                  />
                </div>
                <h3>{t.pausesTitle}</h3>
                {pauses.length === 0 ? <EmptyState message={t.pausesEmpty} /> : pauses.map((row) => (
                  <LedgerRow
                    key={row.scopeId + '-' + row.chainId}
                    label={row.scopeId}
                    sub={fill(t.pauseLine, {
                      chainId: row.chainId,
                      scopeKind: row.scopeKind + ' · ' + row.source,
                      reason: row.reason || t.noReason,
                    })}
                  />
                ))}
              </>
            ) : null}
          </QueryHandoff>
          <h3>{t.actionTitle}</h3>
          {canUpdate ? (
            <>
              <p className="text-sm text-muted">{t.actionNote}</p>
              <form onSubmit={onAction}>
                <TextInputField
                  label={t.chainField.label}
                  placeholder={t.chainField.placeholder}
                  type="number"
                  min={1}
                  step={1}
                  required
                  value={chainId}
                  onChange={(e) => setChainId(e.target.value)}
                />
                <SelectField
                  label={t.scopeField.label}
                  options={t.scopeField.options}
                  required
                  value={scopeKind}
                  onChange={(e) => setScopeKind(e.target.value)}
                />
                <TextInputField
                  label={t.scopeIdField.label}
                  placeholder={t.scopeIdField.placeholder}
                  required={scopeKind === 'project'}
                  value={scopeId}
                  onChange={(e) => setScopeId(e.target.value)}
                />
                <FormField label={t.reasonField.label}>
                  <Input
                    placeholder={t.reasonField.placeholder}
                    value={reason}
                    onChange={(e) => setReason(e.target.value)}
                  />
                </FormField>
                <div className="flex flex-wrap gap-2">
                  <BlacklistActionButton
                    action="pause"
                    pending={pause.isPending}
                    success={completedAction === 'pause'}
                    disabled={resume.isPending}
                    label={t.pauseSubmit}
                    onSelect={() => {
                      action.current = 'pause';
                    }}
                  />
                  <BlacklistActionButton
                    action="resume"
                    pending={resume.isPending}
                    success={completedAction === 'resume'}
                    disabled={pause.isPending}
                    label={t.resumeSubmit}
                    onSelect={() => {
                      action.current = 'resume';
                    }}
                  />
                </div>
              </form>
            </>
          ) : (
            <p className="text-sm text-muted">{permissionError ? head.permissionUnavailable : t.noUpdatePermission}</p>
          )}
        </>
      </PermissionHandoff>
      {result ? <p className="text-sm">{result}</p> : null}
    </RiskOperationsPanel>
  );
}

function BlacklistActionButton({
  action,
  pending,
  success,
  disabled,
  label,
  onSelect,
}: {
  action: 'pause' | 'resume';
  pending: boolean;
  success: boolean;
  disabled: boolean;
  label: string;
  onSelect: () => void;
}) {
  return (
    <ActionButton
      type="submit"
      name="action"
      value={action}
      pending={pending}
      success={success}
      pendingLabel={text.common.loading}
      successLabel={text.riskOperations.head.done}
      onClick={onSelect}
      disabled={disabled}
    >
      {label}
    </ActionButton>
  );
}

function FunnelSection() {
  const t = text.riskOperations.funnel;
  const head = text.riskOperations.head;
  const [days, setDays] = useState('30');
  const daysNum = Number(days) || 30;
  const funnelQ = useAnalyticsFunnel(daysNum);
  const rows = funnelQ.data?.funnel ?? [];

  return (
    <RiskOperationsPanel copy={t}>
      <TextInputField
        label={t.daysField.label}
        type="number"
        min={1}
        max={365}
        step={1}
        inputMode="numeric"
        value={days}
        onChange={(e) => setDays(e.target.value)}
      />
      <QueryHandoff
        query={funnelQ}
        loadFailedText={head.loadFailed}
        loadingLabel={text.common.loading}
        rows={2}
      >
        {funnelQ.data ? (
          <>
            <p className="text-sm text-muted">
              {fill(t.period, { start: funnelQ.data.periodStart, end: funnelQ.data.periodEnd, days: funnelQ.data.days })}
            </p>
            <div className="wrap-anywhere">
              <DataTable
                columns={[
                  {
                    key: 'project',
                    header: t.projectHeading,
                    render: (row) => fill(t.line, { project: row.projectName, chainId: row.chainId, symbol: row.tokenSymbol }),
                  },
                  {
                    key: 'counts',
                    header: t.countsHeading,
                    render: (row) => fill(t.counts, {
                        created: row.funnel.totalCreated,
                        paid: row.funnel.totalPaid,
                        swept: row.funnel.totalSwept,
                      }),
                  },
                  {
                    key: 'rates',
                    header: t.ratesHeading,
                    render: (row) => fill(t.rates, {
                        toPaid: row.funnel.createdToPaidRate,
                        toSwept: row.funnel.paidToSweptRate,
                        overall: row.funnel.overallConversionRate,
                      }),
                  },
                ]}
                rows={rows}
                rowKey={(row) => row.projectId + '-' + row.chainId + '-' + row.tokenAddress}
                empty={<EmptyState message={t.empty} />}
              />
            </div>
          </>
        ) : null}
      </QueryHandoff>
    </RiskOperationsPanel>
  );
}

function LiveEventsSection() {
  const t = text.riskOperations.liveEvents;
  const live = useLiveEvents();
  const statusLine = live.status === 'open' ? t.open : live.status === 'connecting' ? t.connecting : t.closed;

  return (
    <RiskOperationsPanel copy={t}>
      <p className="text-sm">{statusLine}</p>
      {live.events.length === 0 ? (
        <EmptyState message={t.empty} />
      ) : (
        <div>
          {live.events.map((event, i) => (
            <LedgerRow key={i} label={event} />
          ))}
        </div>
      )}
    </RiskOperationsPanel>
  );
}
