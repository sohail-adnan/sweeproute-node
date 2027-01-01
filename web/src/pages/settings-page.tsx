import { useState } from 'react';
import { useNavigate } from 'react-router-dom';
import { StatusBadge } from '../components/ui/badge';
import { Button } from '../components/ui/button';
import { ErrorNote } from '../components/ui/error-note';
import { Input } from '../components/ui/form-field';
import { LedgerRow } from '../components/ui/ledger-row';
import { Panel } from '../components/ui/panel';
import { useTheme } from '../components/shell/use-theme';
import { pageById } from '../config/nav';
import { text } from '../config/text';
import { SettingsPage as SettingsLayout } from '../layouts/settings-page';
import { useConfigSurface, useOverview, useUpdateConfigValue } from '../lib/api/hooks';
import type { ConfigSurfaceEntry } from '../lib/api/types';

// Settings (packet F4): the retired pageSettings() — one panel of
// ledger rows from the overview's tenant record (business name,
// mode, operator fee wallet), the fixed platform fee line, the
// testnet environment line with its Waiting badge, and the theme
// row whose button flips the theme. The retired button clicked the
// shell's own theme button; the framework's shell theme switch is
// the shared useTheme hook, and this button calls the same toggle.
// The three shortcut buttons under the panel are the retired page's
// own, to the Cloud link, Backup and Security pages.
//
// Story N9 adds the central-configuration panel below: every key
// the node's central config carries, grouped as the API groups
// them, with the value's source, the boot-only honesty line, and
// edits that travel the config API only. Secret-bearing keys show
// set state and never a value; the three proposed-extension
// groups the API names as excluded are listed with their reason
// instead of controls.
import { LoadingSkeleton as PageLoadingSkeleton } from '../components/ui/skeleton';
export function SettingsPage() {
  const page = pageById('settings');
  const t = text.admin.settings;
  const navigate = useNavigate();
  const { toggle } = useTheme();
  const overviewQ = useOverview();
  const tenant = overviewQ.data?.tenant;

  return (
    <SettingsLayout title={page.title} sub={page.sub}>
      <Panel title={t.panelTitle}>
        <div>
          <LedgerRow label={t.business} sub={tenant?.name || t.nameUnavailable} />
          <LedgerRow label={t.mode} sub={tenant?.mode || t.modeUnavailable} />
          <LedgerRow label={t.feeWallet} sub={tenant?.operatorCollector || t.feeWalletUnset} />
          <LedgerRow label={t.platformFee} sub={t.platformFeeValue} />
          <LedgerRow label={t.environment} sub={t.environmentValue}>
            <StatusBadge status="pending" />
          </LedgerRow>
          <LedgerRow label={t.theme} sub={t.themeValue}>
            <Button variant="ghost" onClick={toggle}>
              {t.themeButton}
            </Button>
          </LedgerRow>
        </div>
        <div className="mt-3 flex flex-wrap gap-2">
          {[
            { label: t.cloudLink, target: pageById('cloud').path },
            { label: t.backup, target: pageById('backup').path },
            { label: t.security, target: pageById('security').path },
          ].map((shortcut) => (
            <Button
              key={shortcut.target}
              variant="ghost"
              onClick={() => navigate(shortcut.target)}
            >
              {shortcut.label}
            </Button>
          ))}
        </div>
      </Panel>
      <ConfigPanel />
    </SettingsLayout>
  );
}

const GROUP_LABELS: Record<string, (t: typeof text.settingsConfig.configGroups) => string> = {
  server: (t) => t.groupServer,
  chains: (t) => t.groupChains,
  'operator-and-cloud': (t) => t.groupOperatorAndCloud,
  'background-workers': (t) => t.groupBackgroundWorkers,
  backup: (t) => t.groupBackup,
  'secrets-and-provider': (t) => t.groupSecretsAndProvider,
  integrations: (t) => t.groupIntegrations,
  'risk-and-fees': (t) => t.groupRiskAndFees,
  telemetry: (t) => t.groupTelemetry,
  'fiat-regions': (t) => t.groupFiatRegions,
};

function sourceLabel(entry: ConfigSurfaceEntry): string {
  const sources = text.settingsConfig.config.sources;
  if (entry.source === 'environment') return sources[0];
  if (entry.source === 'file') return sources[1];
  return sources[2];
}

function ConfigPanel() {
  const t = text.settingsConfig.config;
  const configQ = useConfigSurface();
  const data = configQ.data;

  const groups: { id: string; entries: ConfigSurfaceEntry[] }[] = [];
  for (const entry of data?.entries ?? []) {
    const existing = groups.find((group) => group.id === entry.group);
    if (existing) existing.entries.push(entry);
    else groups.push({ id: entry.group, entries: [entry] });
  }

  return (
    <Panel title={t.configPanelTitle} sub={t.configPanelSub}>
      {configQ.isLoading ? <PageLoadingSkeleton label={t.configLoading} rows={2} /> : null}
      {configQ.isError ? (
        <ErrorNote title={text.common.errorTitle} body={t.configLoadFailed} />
      ) : null}
      {data ? (
        <div>
          <LedgerRow label={t.configFile} sub={data.configFile ?? t.configNoFile} />
          {groups.map((group) => (
            <div key={group.id} className="mt-4">
              <h3 className="text-sm font-bold">{GROUP_LABELS[group.id]?.(text.settingsConfig.configGroups) ?? group.id}</h3>
              <div>
                {group.entries.map((entry) => (
                  <ConfigEntryRow key={entry.key} entry={entry} />
                ))}
              </div>
            </div>
          ))}
          {data.excludedGroups.length > 0 ? (
            <div className="mt-4">
              <h3 className="text-sm font-bold">{text.settingsConfig.configEdit.excludedTitle}</h3>
              <div>
                {data.excludedGroups.map((group) => (
                  <LedgerRow
                    key={group.id}
                    label={group.label}
                    sub={`${group.keys.join(', ')} — ${group.reason}`}
                  />
                ))}
              </div>
            </div>
          ) : null}
        </div>
      ) : null}
    </Panel>
  );
}

function ConfigEntryRow({ entry }: { entry: ConfigSurfaceEntry }) {
  const t = text.settingsConfig.config;
  const te = text.settingsConfig.configEdit;
  const update = useUpdateConfigValue();
  const [editing, setEditing] = useState(false);
  const [draft, setDraft] = useState('');
  const [saved, setSaved] = useState(false);
  const [failed, setFailed] = useState('');

  const shown = entry.secret
    ? entry.isSet
      ? t.states[0]
      : t.states[1]
    : (entry.value ?? t.states[1]);
  const subParts = [sourceLabel(entry), te.restartNote];
  if (entry.secret) subParts.push(t.secretNote);
  if (entry.pendingValue !== null) subParts.push(`${te.pendingNote} ${entry.pendingValue}`);
  if (!entry.writable && entry.writeBlockedReason) subParts.push(entry.writeBlockedReason);

  const save = () => {
    setFailed('');
    update.mutate(
      { key: entry.key, value: draft },
      {
        onSuccess: () => {
          setEditing(false);
          setSaved(true);
        },
        onError: (err) => {
          setSaved(false);
          setFailed(err instanceof Error ? err.message : te.saveNotes[1]);
        },
      },
    );
  };

  return (
    <LedgerRow label={entry.key} sub={subParts.join(' · ')}>
      {editing ? (
        <span className="flex flex-col gap-2">
          <Input
            aria-label={`${te.newValueLabel}: ${entry.key}`}
            value={draft}
            onChange={(event) => setDraft(event.target.value)}
          />
          <span className="flex justify-end gap-2">
            <Button variant="ghost" onClick={() => setEditing(false)}>
              {te.cancel}
            </Button>
            <Button onClick={save} disabled={update.isPending}>
              {te.save}
            </Button>
          </span>
          {failed ? <ErrorNote title={text.common.errorTitle} body={failed} /> : null}
        </span>
      ) : (
        <span className="flex flex-col items-end gap-1">
          <span>{shown}</span>
          {entry.writable ? (
            <Button
              variant="ghost"
              onClick={() => {
                setDraft(entry.value ?? '');
                setSaved(false);
                setEditing(true);
              }}
            >
              {te.edit}
            </Button>
          ) : null}
          {saved ? <span className="text-sm text-muted">{te.saveNotes[0]}</span> : null}
        </span>
      )}
    </LedgerRow>
  );
}
