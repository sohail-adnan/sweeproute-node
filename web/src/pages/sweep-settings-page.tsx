import { OptionalFeatureError, StatusBadge, MutationButton, EmptyState, FormField, Input, Select, LedgerRow, Panel } from '../components/ui';
import { useState, type FormEvent } from 'react';
import { renderPageQueryState } from '../components/ui/page-query-state';
import { CHAIN_META, CHAIN_ORDER, chainName, chainOptionLabel } from '../config/chains';
import { pageById } from '../config/nav';
import { fill, text } from '../config/text';
import { SettingsPage } from '../layouts/settings-page';
import { useProjects, useSaveSweepSettings, useSweepSettings } from '../lib/api/hooks';
import { dollarsToUnits, formatTokenUnits } from '../lib/utils';

const FEE_STATUSES = ['planned', 'pending', 'live'] as const;

// Sweep settings (packet F3): the retired pageSweepSettings() — a
// project picker (removed projects included, marked as such), the
// project's saved settings as ledger rows, and the save form
// (network, smallest sweep in dollars, longest wait in hours, fee
// status). The retired page loaded the first project's settings on
// open and reloaded them after a save; the hooks do the same. The
// save sends the retired body verbatim: the dollar amount converted
// at the network's decimals, a zero address-activation balance, the
// wait clamped to at least a minute, and the fixed contract rate.
import { LoadingSkeleton } from '../components/ui/skeleton';
export function SweepSettingsPage() {
  const page = pageById('sweep-settings');
  const projectsQ = useProjects();
  const saveSettings = useSaveSweepSettings();
  const t = text.merchants.sweep;

  const [projectId, setProjectId] = useState('');
  const [chainId, setChainId] = useState<number>(CHAIN_ORDER[0]);
  const [minDollars, setMinDollars] = useState('0');
  const [waitHours, setWaitHours] = useState('6');
  const [feeStatus, setFeeStatus] = useState<string>('planned');
  const [msg, setMsg] = useState('');

  const projects = projectsQ.data?.projects ?? [];
  // The retired select showed its first option until the operator
  // chose; the controlled select keeps the same effective value.
  const selectedProject = projectId || projects[0]?.id || '';
  const settingsQ = useSweepSettings(selectedProject || undefined);

  if (projectsQ.isLoading || projectsQ.isError) {
    return renderPageQueryState(
      page,
      'settings',
      projectsQ.isLoading,
      () => void projectsQ.refetch(),
    );
  }

  const settings = settingsQ.data?.settings ?? [];

  const onSave = (event: FormEvent) => {
    event.preventDefault();
    if (!selectedProject) {
      setMsg(t.needProject);
      return;
    }
    const meta = CHAIN_META[chainId];
    if (!meta) return;
    const minUnits = dollarsToUnits(minDollars || '0', meta.decimals);
    if (minUnits === null) {
      setMsg(t.badAmount);
      return;
    }
    saveSettings.mutate(
      {
        projectId: selectedProject,
        body: {
          chainId,
          minSweepAmount: minUnits,
          addressActivationBalance: '0',
          maxSweepWaitSecs: Math.max(60, Math.round(Number(waitHours || 6) * 3600)),
          feeStatus,
          contractRateBps: 100,
        },
      },
      {
        onSuccess: () => {
          setMsg(t.saved);
        },
        onError: (err) => {
          setMsg(err.message);
        },
      },
    );
  };

  return (
    <SettingsPage title={page.title} sub={page.sub}>
      <Panel title={t.panelTitle} sub={t.panelSub}>
        <FormField label={t.projectLabel}>
          <Select
            name="projectId"
            required
            value={selectedProject}
            onChange={(e) => setProjectId(e.target.value)}
          >
            {projects.length === 0 ? (
              <option value="">{t.noProjectOption}</option>
            ) : (
              projects.map((project) => (
                <option key={project.id} value={project.id}>
                  {project.name + (project.disabledAt ? t.removedSuffix : '')}
                </option>
              ))
            )}
          </Select>
        </FormField>

        {!selectedProject ? (
          <EmptyState message={t.pickProject} />
        ) : settingsQ.isLoading ? (
          <LoadingSkeleton label={t.loadingSettings} rows={2} />
        ) : settingsQ.isError ? (
          <OptionalFeatureError error={settingsQ.error} />
        ) : settings.length === 0 ? (
          <EmptyState message={t.noSettings} />
        ) : (
          <div>
            {settings.map((setting) => (
              <LedgerRow
                key={setting.id}
                label={chainName(setting.chainId)}
                sub={fill(t.settingSub, {
                  amount: formatTokenUnits(setting.minSweepAmount, setting.tokenDecimals),
                  symbol: setting.tokenSymbol,
                  hours: Math.round(setting.maxSweepWaitSecs / 3600),
                  status: setting.feeStatus,
                })}
              >
                <StatusBadge status={setting.feeStatus} />
              </LedgerRow>
            ))}
          </div>
        )}
      </Panel>

      <Panel title={t.savePanelTitle}>
        <form onSubmit={onSave}>
          <FormField label={t.networkLabel}>
            <Select name="chainId" value={chainId} onChange={(e) => setChainId(Number(e.target.value))}>
              {CHAIN_ORDER.map((id) => (
                <option key={id} value={id}>
                  {chainOptionLabel(id)}
                </option>
              ))}
            </Select>
          </FormField>
          <FormField label={t.minDollarsLabel}>
            <Input
              name="minDollars"
              inputMode="decimal"
              value={minDollars}
              onChange={(e) => setMinDollars(e.target.value)}
            />
          </FormField>
          <FormField label={t.waitHoursLabel}>
            <Input
              name="waitHours"
              type="number"
              min="1"
              value={waitHours}
              onChange={(e) => setWaitHours(e.target.value)}
            />
          </FormField>
          <FormField label={t.feeStatusLabel}>
            <Select name="feeStatus" value={feeStatus} onChange={(e) => setFeeStatus(e.target.value)}>
              {FEE_STATUSES.map((status) => (
                <option key={status} value={status}>
                  {t.feeStatusOptions[status]}
                </option>
              ))}
            </Select>
          </FormField>
          <MutationButton
            variant="primary"
            type="submit"
          mutation={saveSettings}
          labels={t.saveAction}>
            {t.save}
          </MutationButton>
          <p className="mt-2 text-sm text-muted" role="status">
            {msg}
          </p>
        </form>
      </Panel>
    </SettingsPage>
  );
}
