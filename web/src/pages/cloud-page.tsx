import { StatusBadge, MutationButton, EmptyState, FormField, Input, LedgerRow, Panel, OptionalFeatureQueryContent, ReadState } from '../components/ui';
import { useState, type FormEvent } from 'react';
import { pageById } from '../config/nav';
import { text } from '../config/text';
import { SettingsPage } from '../layouts/settings-page';
import { useCloudStatus, useCollectorAudit, useVetoCollector } from '../lib/api/hooks';
import type { CollectorAuditEntry } from '../lib/api/types';

// Cloud link (packet F4): the retired pageCloud() — three panels.
// The connection panel reads the shared cloud-status hook: the
// plain state line (connected / standalone / not connected), the
// mode and the active address. The audit panel lists the announced
// platform fee wallet changes, newest last twenty first, exactly as
// recorded; when the audit read fails (no cloud link on this node)
// the panel says so with the retired line instead of an error. The
// veto form posts the network number and change number; its status
// line carries the server's answer either way, as the retired form
// did.
/** The collector audit panel's body: the shared skeleton handoff
 *  while the read is in flight (micro-interaction 1, through
 *  ReadState), the unavailable line on a refusal, the empty line
 *  when nothing is served, and one ledger row per served entry. */
function AuditPanelBody({
  auditQ,
  shown,
}: {
  auditQ: ReturnType<typeof useCollectorAudit>;
  shown: CollectorAuditEntry[];
}) {
  const t = text.overviewPages.cloud;
  if (auditQ.isLoading) {
    return <ReadState status="loading" loadingText={t.auditLoading} loadFailedText={t.auditUnavailable} />;
  }
  if (auditQ.isError) return <EmptyState message={t.auditUnavailable} />;
  if (shown.length === 0) return <EmptyState message={t.auditEmpty} />;
  return (
    <div>
      {shown.map((entry: CollectorAuditEntry, i: number) => {
        const raw = entry as Record<string, unknown>;
        const name = raw.event ?? raw.kind;
        return (
          <LedgerRow
            key={i}
            label={String(typeof name === 'string' && name ? name : t.auditChange).replace(/_/g, ' ')}
            sub={JSON.stringify(entry)}
          />
        );
      })}
    </div>
  );
}

export function CloudPage() {
  const page = pageById('cloud');
  const t = text.overviewPages.cloud;
  const cloudQ = useCloudStatus();
  const auditQ = useCollectorAudit();
  const veto = useVetoCollector();

  const [chainId, setChainId] = useState('');
  const [epoch, setEpoch] = useState('');
  const [msg, setMsg] = useState('');

  const c = cloudQ.data;
  const entries = auditQ.data?.entries ?? [];
  const shown = entries.slice(-20).reverse();

  const onVeto = (event: FormEvent) => {
    event.preventDefault();
    veto.mutate(
      { chainId: Number(chainId), epoch: Number(epoch) },
      {
        onSuccess: () => setMsg(t.vetoed),
        onError: (err) => setMsg(err.message),
      },
    );
  };

  return (
    <SettingsPage title={page.title} sub={page.sub}>
      <Panel title={t.panelTitle} sub={t.panelSub}>
        <OptionalFeatureQueryContent query={cloudQ} loadingMessage={t.loading}>
          {c ? (
          <div>
            <LedgerRow
              label={t.connection}
              sub={c.healthy ? t.connected : c.mode === 'standalone' ? t.standalone : t.notConnected}
            >
              <StatusBadge status={c.healthy ? 'live' : 'pending'} />
            </LedgerRow>
            <LedgerRow label={t.mode} sub={c.mode || t.modeUnavailable} />
            <LedgerRow label={t.activeAddress} sub={c.activeEndpoint || t.noneNow} />
          </div>
        ) : null}
        </OptionalFeatureQueryContent>
      </Panel>

      <Panel title={t.auditTitle} sub={t.auditSub}>
        <AuditPanelBody auditQ={auditQ} shown={shown} />
      </Panel>

      <Panel title={t.vetoTitle} sub={t.vetoSub}>
        <form onSubmit={onVeto}>
          <FormField label={t.chainIdLabel}>
            <Input
              name="chainId"
              inputMode="numeric"
              required
              placeholder={t.chainIdPlaceholder}
              value={chainId}
              onChange={(e) => setChainId(e.target.value)}
            />
          </FormField>
          <FormField label={t.epochLabel}>
            <Input
              name="epoch"
              inputMode="numeric"
              required
              value={epoch}
              onChange={(e) => setEpoch(e.target.value)}
            />
          </FormField>
          <MutationButton
          mutation={veto}
          labels={t.vetoAction}
            variant="danger"
            type="submit">
            {t.vetoSubmit}
          </MutationButton>
          <p className="mt-2 text-sm text-muted" role="status">
            {msg}
          </p>
        </form>
      </Panel>
    </SettingsPage>
  );
}
