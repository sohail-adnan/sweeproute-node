import { Button, MutationButton, EmptyState, Panel, ProjectPicker, useProjectSelection, ReadState, FormField, Input, Select } from '../components/ui';
import { useState, type FormEvent } from 'react';
import { MerchantWalletDetail, OperatorWalletDetail } from './wallet-registry-detail';
import { FeeState, RegistryAudit } from './wallet-registry-fee';
import { AllowanceLine, SectionState, WalletHead, minor, readStatus } from './wallet-registry-shared';
import { pageById } from '../config/nav';
import { fill, text } from '../config/text';
import { ListPage } from '../layouts/list-page';
import {
  useMerchantWallets,
  useOperatorWallets,
  useWalletRegistryAction,
} from '../lib/api/hooks';
import type { RegisterWalletRegistryRequest, WalletRegistryEntry } from '../lib/api/types';

// Wallet registry (story N4): the wallet registry's twelve routes
// as one screen. The operator wallets (list, register, one, verify,
// status, allowance), one merchant's wallets (list, register, one,
// status), the fee pulls and the registry audit all bind the routes
// of src/api/wallet_registry.rs through the per-area hooks; every
// amount is rendered exactly as the node serves it (minor units)
// and no fee is ever worked out here — the fee rule panel states
// the settled rule, the fee state panel shows the pulls the node
// recorded. Two fee surfaces stay honestly planned, with their
// reasons on the screen: the fee_owed list and the fee-sweep
// attempts view have no serving route yet (attempts: foundation
// defect G-6), so the screen names the backend packet owed instead
// of inventing rows.
import { LoadingSkeleton } from '../components/ui/skeleton';
export function WalletRegistryPage() {
  const page = pageById('wallet-registry');
  const t = text.walletRegistry;
  const { projectsQ, projects, selectedProject, setProjectId } = useProjectSelection();

  return (
    <ListPage title={page.title} sub={page.sub}>
      <Panel>
        <p className="text-sm text-muted">{t.feeRule}</p>
      </Panel>
      <WalletScopeSection scope="operator" />
      <Panel title={t.merchant.panelTitle} sub={t.merchant.panelSub}>
        {projectsQ.isLoading ? (
          <LoadingSkeleton label={text.common.loading} rows={2} />
        ) : projectsQ.isError ? (
          <ReadState
            status="error"
            loadingText={text.common.loading}
            loadFailedText={t.loadFailed}
            errorMessage={projectsQ.error?.message}
          />
        ) : (
          <>
            <ProjectPicker
              label={t.merchant.projectLabel}
              noProjectOption={t.merchant.noProjectOption}
              projects={projects}
              value={selectedProject}
              onChange={setProjectId}
            />
            {!selectedProject ? (
              <EmptyState message={t.merchant.noProject} />
            ) : (
              <WalletScopeSection scope="merchant" projectId={selectedProject} />
            )}
          </>
        )}
      </Panel>
      <FeeState />
      <Panel title={t.planned.feeOwedTitle}>
        <p className="text-sm text-muted">{t.planned.feeOwed}</p>
      </Panel>
      <Panel title={t.planned.feeSweepTitle}>
        <p className="text-sm text-muted">{t.planned.feeSweep}</p>
      </Panel>
      <RegistryAudit />
    </ListPage>
  );
}

// One wallet scope's section (operator or one merchant): the
// served entries with their rows, the status action each row
// carries, the detail of the row the operator opened, and the
// section's register form underneath. Both scopes run the same
// section; the scope names which list read serves it, which
// status action its rows build, and — operator only — the verify
// and allowance row actions. The operator section carries its own
// panel; the merchant section renders inside the merchant panel
// the page already opened.
function WalletScopeSection({ scope, projectId }: { scope: 'operator' | 'merchant'; projectId?: string }) {
  const t = text.walletRegistry;
  const operatorQ = useOperatorWallets(scope === 'operator');
  const merchantQ = useMerchantWallets(scope === 'merchant' ? projectId : undefined);
  const walletsQ = scope === 'operator' ? operatorQ : merchantQ;
  const action = useWalletRegistryAction();
  const [selectedId, setSelectedId] = useState('');
  const [msg, setMsg] = useState('');

  const onStatus = (entry: WalletRegistryEntry, next: string) => {
    const callbacks = {
      onSuccess: () => setMsg(t.actions.statusSaved),
      onError: (err: Error) => setMsg(err.message),
    };
    if (scope === 'merchant' && projectId) {
      action.mutate({ kind: 'merchant-status', projectId, walletId: entry.id, body: { status: next } }, callbacks);
    } else {
      action.mutate({ kind: 'operator-status', walletId: entry.id, body: { status: next } }, callbacks);
    }
  };

  const wallets = walletsQ.data?.wallets ?? [];
  const section = (
    <div>
      <SectionState
        status={readStatus(walletsQ)}
        errorMessage={walletsQ.error?.message}
        isEmpty={wallets.length === 0}
        emptyMessage={scope === 'operator' ? t.operator.empty : t.merchant.empty}
      />
      {wallets.map((entry) => (
        <div key={entry.id}>
          <WalletRow
            entry={entry}
            statusPending={action.isPending}
            statusSuccess={action.isSuccess}
            onView={() => setSelectedId(entry.id)}
            onStatus={(next) => onStatus(entry, next)}
          />
          {scope === 'operator' ? <OperatorWalletActions walletId={entry.id} /> : null}
        </div>
      ))}
      {msg ? (
        <p className="mt-2 text-sm text-muted" role="status">
          {msg}
        </p>
      ) : null}
      {selectedId ? (
        scope === 'operator' ? (
          <OperatorWalletDetail walletId={selectedId} />
        ) : (
          <MerchantWalletDetail projectId={projectId ?? ''} walletId={selectedId} />
        )
      ) : null}
      <RegisterWalletForm scope={scope} projectId={projectId} />
    </div>
  );
  return scope === 'operator' ? (
    <Panel title={t.operator.panelTitle} sub={t.operator.panelSub}>
      <p className="text-sm text-muted">{t.operator.panelNote}</p>
      {section}
    </Panel>
  ) : (
    section
  );
}

// One registry wallet row: the served fields, then the row's
// actions — View wallet (the single-wallet read) and the status
// select with its apply button.
function WalletRow({
  entry,
  onView,
  onStatus,
  statusPending,
  statusSuccess,
}: {
  entry: WalletRegistryEntry;
  onView: () => void;
  onStatus: (status: string) => void;
  statusPending: boolean;
  statusSuccess: boolean;
}) {
  const t = text.walletRegistry;
  const [status, setStatus] = useState(entry.statusName);
  return (
    <div className="border-b border-line py-3 last:border-b-0">
      <WalletHead entry={entry} />
      <AllowanceLine entry={entry} />
      {entry.limitMinor !== null && entry.limitMinor !== undefined ? (
        <p className="text-sm text-muted">{fill(t.wallet.limitLine, { limit: minor(entry.limitMinor) })}</p>
      ) : null}
      <div className="mt-2 flex flex-wrap items-end gap-2">
        <Button size="sm" variant="ghost" onClick={onView}>
          {t.wallet.view}
        </Button>
        <Select
          aria-label={fill(t.actions.statusLabel, { id: entry.id })}
          className="w-36"
          value={status}
          onChange={(e) => setStatus(e.target.value)}
        >
          {Object.entries(t.actions.statusOptions).map(([value, label]) => (
            <option key={value} value={value}>
              {label}
            </option>
          ))}
        </Select>
        <MutationButton
          size="sm"
          onClick={() => onStatus(status)}
        mutation={{ isPending: statusPending, isSuccess: statusSuccess }}
        labels={t.actions.statusAction}>
          {t.actions.applyStatus}
        </MutationButton>
      </div>
    </div>
  );
}

// One inline action: a text input and its button, the pair the
// operator row actions are built from.
function InlineAction({
  label,
  placeholder,
  value,
  onChange,
  buttonLabel,
  disabled,
  onAct,
  numeric = false,
}: {
  label: string;
  placeholder: string;
  value: string;
  onChange: (value: string) => void;
  buttonLabel: string;
  disabled: boolean;
  onAct: () => void;
  numeric?: boolean;
}) {
  return (
    <>
      <Input
        aria-label={label}
        inputMode={numeric ? 'numeric' : undefined}
        className="w-44"
        placeholder={placeholder}
        value={value}
        onChange={(e) => onChange(e.target.value)}
      />
      <Button size="sm" variant="ghost" disabled={disabled} onClick={onAct}>
        {buttonLabel}
      </Button>
    </>
  );
}

// The two operator-only row actions: record an attestation (the
// verify route; bank evidence is never offered here, so an
// attestation can never be dressed up as bank verification) and
// approve a fee-pull allowance cap.
function OperatorWalletActions({ walletId }: { walletId: string }) {
  const t = text.walletRegistry.actions;
  const action = useWalletRegistryAction();
  const [by, setBy] = useState('');
  const [cap, setCap] = useState('');
  const [msg, setMsg] = useState('');
  return (
    <div className="flex flex-wrap items-end gap-2 pb-3">
      <InlineAction
        label={t.attestedByLabel}
        placeholder={t.attestedByPlaceholder}
        value={by}
        onChange={setBy}
        buttonLabel={t.recordAttestation}
        disabled={action.isPending}
        onAct={() =>
          action.mutate(
            {
              kind: 'verify-operator',
              walletId,
              body: {
                verification: {
                  evidence: 'attestation',
                  by: by.trim(),
                  at: Math.floor(Date.now() / 1000),
                },
              },
            },
            { onSuccess: () => setMsg(t.attestationSaved), onError: (err) => setMsg(err.message) },
          )
        }
      />
      <InlineAction
        label={t.allowance.label}
        placeholder={t.allowance.placeholder}
        value={cap}
        onChange={setCap}
        buttonLabel={t.allowance.approve}
        disabled={action.isPending}
        numeric
        onAct={() => {
          const capMinor = Number(cap);
          if (!cap || !Number.isSafeInteger(capMinor) || capMinor < 0) {
            setMsg(t.allowance.error);
            return;
          }
          action.mutate(
            { kind: 'operator-allowance', walletId, body: { capMinor } },
            { onSuccess: () => setMsg(t.allowance.saved), onError: (err) => setMsg(err.message) },
          );
        }}
      />
      {msg ? (
        <p className="text-sm text-muted" role="status">
          {msg}
        </p>
      ) : null}
    </div>
  );
}

// The register form, shared by the operator and merchant scopes:
// the same body shape goes to the operator route or to the picked
// project's route, as the scope prop names. The three text fields
// are one mapped field set; the kind select and the chain-or-rail
// select are single controls.
function RegisterWalletForm({
  scope,
  projectId,
}: {
  scope: 'operator' | 'merchant';
  projectId?: string;
}) {
  const t = text.walletRegistry;
  const action = useWalletRegistryAction();
  const [values, setValues] = useState({ id: '', identifier: '', currency: '' });
  const [kindState, setKindState] = useState({ kind: 'stablecoin', chain: 'base', rail: 'upi' });
  const [msg, setMsg] = useState('');
  const { kind, chain, rail } = kindState;

  const fields = [
    { key: 'id', label: t.register.id.label, name: 'walletId', placeholder: t.register.id.placeholder },
    { key: 'identifier', label: t.register.identifier.label, name: 'identifier', placeholder: t.register.identifier.placeholder },
    { key: 'currency', label: t.register.currency.label, name: 'currency', placeholder: t.register.currency.placeholder },
  ] as const;

  const onSubmit = (event: FormEvent) => {
    event.preventDefault();
    const body: RegisterWalletRegistryRequest = {
      id: values.id.trim(),
      kind: kind === 'stablecoin' ? { kind: 'stablecoin', chain } : { kind: 'fiat', rail },
      identifier: values.identifier.trim(),
      currency: values.currency.trim(),
    };
    const callbacks = {
      onSuccess: () => setMsg(t.register.done),
      onError: (err: Error) => setMsg(err.message),
    };
    if (scope === 'merchant') {
      if (!projectId) {
        setMsg(t.register.needProject);
        return;
      }
      action.mutate({ kind: 'register-merchant', projectId, body }, callbacks);
    } else {
      action.mutate({ kind: 'register-operator', body }, callbacks);
    }
  };

  const chainOrRail = kind === 'stablecoin' ? chain : rail;
  return (
    <form onSubmit={onSubmit} className="mt-4 border-t border-line pt-4">
      <h3>{t.register.panelTitle}</h3>
      <p className="text-sm text-muted">{t.register.panelSub}</p>
      {fields.map((field) => (
        <FormField key={field.key} label={field.label}>
          <Input
            name={field.name}
            required
            placeholder={field.placeholder}
            value={values[field.key]}
            onChange={(e) => setValues((v) => ({ ...v, [field.key]: e.target.value }))}
          />
        </FormField>
      ))}
      <FormField label={t.register.kindLabel}>
        <Select name="kind" value={kind} onChange={(e) => setKindState((v) => ({ ...v, kind: e.target.value }))}>
          <option value="stablecoin">{t.register.kindStablecoinOption}</option>
          <option value="fiat">{t.register.kindFiatOption}</option>
        </Select>
      </FormField>
      <FormField label={kind === 'stablecoin' ? t.register.selects.chainLabel : t.register.selects.railLabel}>
        <Select
          name={kind === 'stablecoin' ? 'chain' : 'rail'}
          value={chainOrRail}
          onChange={(e) => setKindState((v) => ({ ...v, [kind === 'stablecoin' ? 'chain' : 'rail']: e.target.value }))}
        >
          {(kind === 'stablecoin'
            ? ['base', 'bsc', 'bitcoin', 'solana']
            : ['upi', 'iban', 'pix', 'promptPay', 'vietQr', 'payNow', 'duitNow', 'qrPh', 'qris']
          ).map((value) => (
            <option key={value} value={value}>
              {value}
            </option>
          ))}
        </Select>
      </FormField>
      <MutationButton
        variant="primary"
        type="submit"
      mutation={action}
      labels={t.register.submitAction}>
        {scope === 'merchant' ? t.register.submitMerchant : t.operator.registerSubmit}
      </MutationButton>
      <p className="mt-2 text-sm text-muted" role="status">
        {msg}
      </p>
    </form>
  );
}
