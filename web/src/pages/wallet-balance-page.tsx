import { useState, type FormEvent, type ReactNode } from 'react';
import { useNavigate } from 'react-router-dom';
import { Button, EmptyState, ErrorNote, FormField, Input, MutationButton, OptionalFeatureError, Panel, Select } from '../components/ui';
import { pageById } from '../config/nav';
import { fill, text } from '../config/text';
import { DetailPage } from '../layouts/detail-page';
import {
  useApproveOfframpChange,
  useCancelOfframpChange,
  useCreateOfframpJob,
  useOfframpBalances,
  useOfframpConnection,
  useProjects,
  useRecordOfframpTransfer,
  useSaveOfframpConnection,
} from '../lib/api/hooks';
import type { OfframpBalance, OfframpConnectionResponse, OfframpJob, OfframpTransfer } from '../lib/api/types';
import type { EthereumProvider } from '../lib/escrow';
import { offrampEstimateNote, signTransferWithWallet } from '../lib/offramp';
import { formatTokenUnits, toMinorUnits } from '../lib/utils';
import { mutationMessageCallbacks } from '../components/ui/form-message';

// Wallet balance (packet F5): the retired pageWalletBalance() — the
// convert-to-bank notice, the merchant picker (active merchants
// only, as the retired projectSelect() filtered), the exchange
// connection state with its maker-checker pending change, the
// contract-wallet balances with the one-click convert row, and the
// exchange connection form. The retired page re-ran its load()
// after every action; the hooks invalidate the same reads. Two
// recorded adaptations, both in the sign step: the retired page
// replaced its whole message area with the failure line and left
// the convert button disabled, so a refused signature stranded the
// job on the page; here the failure line shows in the row's status
// area and the sign button stays usable while the job still waits
// for its transfer. Nothing else changes: the messages, the order
// they appear in, and the move to Conversions once the transfer is
// recorded are the retired ones. One recorded fix (NAV-CLOSE
// packet): the DetailPage back button goes to the Conversions
// list — the off-ramp list this page feeds — not to the Overview;
// it previously navigated to '/' from all three render states.
// The detail-page shell for this page, in one place for all three
// render states (Gate 6 fix): its back control returns to the
// Conversions list — the off-ramp list this page feeds — per the
// NAV-CLOSE note on WalletBalancePage above.
function BackToConversions({
  title,
  sub,
  onBack,
  children,
}: {
  title: string;
  sub?: string;
  onBack: () => void;
  children: ReactNode;
}) {
  return (
    <DetailPage title={title} sub={sub} backLabel={text.offramp.back} onBack={onBack}>
      {children}
    </DetailPage>
  );
}

import { LoadingSkeleton } from '../components/ui/skeleton';
export function WalletBalancePage() {
  const page = pageById('wallet-balance');
  const t = text.offramp.wallet;
  const navigate = useNavigate();
  const projectsQ = useProjects();
  const [projectId, setProjectId] = useState('');

  const onRetryProjects = () => {
    void projectsQ.refetch();
  };

  const backShell = (children: ReactNode) => (
    <BackToConversions title={page.title} sub={page.sub} onBack={() => navigate(pageById('conversions').path)}>
      {children}
    </BackToConversions>
  );

  if (projectsQ.isLoading) {
    return backShell(<LoadingSkeleton label={text.common.loading} rows={2} />);
  }

  if (projectsQ.isError) {
    return backShell(
        <ErrorNote
          title={text.common.errorTitle}
          body={text.common.errorBody}
          retryLabel={text.common.retry}
          onRetry={onRetryProjects}
        />
    );
  }

  const projects = (projectsQ.data?.projects ?? []).filter((p) => !p.disabledAt);
  // The retired select showed its first option until the operator
  // chose; the controlled select keeps the same effective value.
  const selectedProject = projectId || projects[0]?.id || '';

  return (
    <BackToConversions title={page.title} sub={page.sub} onBack={() => navigate(pageById('conversions').path)}>
      <div className="mb-4 rounded-xl border border-line bg-warn-bg p-4">
        <strong>{t.noticeLead}</strong>
        {t.noticeBody}
      </div>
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
                  {project.name}
                </option>
              ))
            )}
          </Select>
        </FormField>
        {!selectedProject ? (
          <EmptyState message={t.noProject} />
        ) : (
          <>
            <ConnectionStatus projectId={selectedProject} />
            <BalanceList projectId={selectedProject} />
          </>
        )}
      </Panel>
      <ConnectionForm projectId={selectedProject} />
    </BackToConversions>
  );
}

// The connection state line and, when a bank or key change is
// pending, the cooling explanation and the second-member approval
// pair. The retired page read a failed connection read as "no
// connection yet" (its .catch(() => null)); the hook keeps that
// contract, so an error renders the same line here.
function ConnectionStatus({ projectId }: { projectId: string }) {
  const t = text.offramp.wallet;
  const connectionQ = useOfframpConnection(projectId);
  const approveChange = useApproveOfframpChange();
  const cancelChange = useCancelOfframpChange();
  const [msg, setMsg] = useState('');

  if (connectionQ.isLoading) {
    return <LoadingSkeleton label={text.common.loading} rows={2} />;
  }
  const connection = connectionQ.isError ? null : (connectionQ.data?.connection ?? null);
  if (!connection) {
    return <p className="text-sm text-muted">{t.noConnection}</p>;
  }
  const pending = connection.pendingChange ?? null;
  return (
    <div>
      <p className="text-sm text-muted">
        {fill(t.connectionLine, {
          profile: connection.exchangeProfile,
          currency: connection.fiatCurrency,
          bankEntry: connection.bankWalletEntryId,
          rule: connection.sellRule,
          status: connection.status,
        })}
      </p>
      {pending ? (
        <div>
          <p className="text-sm text-muted">
            {t.pendingLead}
            {pending.effectiveAt
              ? fill(t.pendingCooling, {
                  when: new Date(pending.effectiveAt * 1000).toLocaleString(),
                })
              : t.pendingWaiting}
          </p>
          <div className="mt-2 flex flex-wrap gap-2">
            <Button
              size="sm"
              variant="ghost"
              disabled={approveChange.isPending}
              onClick={() =>
                approveChange.mutate(projectId, {
                  onSuccess: () => setMsg(t.approved),
                  onError: (err) => setMsg(err.message),
                })
              }
            >
              {t.approveChange}
            </Button>
            <Button
              size="sm"
              variant="ghost"
              disabled={cancelChange.isPending}
              onClick={() =>
                cancelChange.mutate(projectId, {
                  onSuccess: () => setMsg(t.changeCancelled),
                  onError: (err) => setMsg(err.message),
                })
              }
            >
              {t.cancelChange}
            </Button>
          </div>
          <p className="mt-2 text-sm text-muted" role="status">
            {msg}
          </p>
        </div>
      ) : null}
    </div>
  );
}

function BalanceList({ projectId }: { projectId: string }) {
  const t = text.offramp.wallet;
  const balancesQ = useOfframpBalances(projectId);
  if (balancesQ.isLoading) {
    return <LoadingSkeleton label={text.common.loading} rows={2} />;
  }
  if (balancesQ.isError) {
    return (
      <OptionalFeatureError error={balancesQ.error} />
    );
  }
  const balances = balancesQ.data?.balances ?? [];
  if (balances.length === 0) {
    return <EmptyState message={t.noBalances} />;
  }
  return (
    <div>
      {balances.map((balance) => (
        <BalanceRow key={balance.entryId} balance={balance} projectId={projectId} />
      ))}
    </div>
  );
}

// One wallet's row: its balances, the amount / percent choice and
// the convert action, then — once the job exists — the estimate
// note, the one-signature explanation and the sign button.
function BalanceRow({ balance, projectId }: { balance: OfframpBalance; projectId: string }) {
  const t = text.offramp.wallet;
  const navigate = useNavigate();
  const createJob = useCreateOfframpJob();
  const recordTransfer = useRecordOfframpTransfer();
  const [amount, setAmount] = useState('');
  const [percent, setPercent] = useState('');
  const [created, setCreated] = useState<{ job: OfframpJob; transfer: OfframpTransfer } | null>(null);
  const [signing, setSigning] = useState(false);
  const [msg, setMsg] = useState('');
  const [error, setError] = useState('');

  const dec = balance.decimals === null || balance.decimals === undefined ? 6 : balance.decimals;
  const availText =
    balance.availableBalanceMinor === null || balance.availableBalanceMinor === undefined
      ? text.common.unavailable
      : formatTokenUnits(String(balance.availableBalanceMinor), dec);
  const rawText =
    balance.rawBalanceMinor === null || balance.rawBalanceMinor === undefined
      ? text.common.unavailable
      : formatTokenUnits(String(balance.rawBalanceMinor), dec);

  const onConvert = () => {
    setMsg('');
    setError('');
    const body = percent
      ? { walletEntryId: balance.entryId, percent: Number(percent) }
      : (() => {
          const minor = toMinorUnits(amount, dec);
          return minor === null ? null : { walletEntryId: balance.entryId, amountMinor: minor };
        })();
    if (body === null) {
      setError(fill(t.amountError, { decimals: dec }));
      return;
    }
    createJob.mutate(
      { projectId, body },
      {
        onSuccess: (res) => setCreated({ job: res.job, transfer: res.transfer }),
        onError: (err) => setError(err.message),
      },
    );
  };

  const onSign = async () => {
    if (!created) return;
    setSigning(true);
    setError('');
    try {
      const ethereum = (window as { ethereum?: EthereumProvider }).ethereum;
      const outcome = await signTransferWithWallet(created.transfer, { ethereum });
      if (outcome.kind === 'no-wallet') {
        setMsg(t.noWallet);
        setSigning(false);
        return;
      }
      if (outcome.kind === 'switch-chain') {
        setMsg(t.switchChain);
        setSigning(false);
        return;
      }
      setMsg(fill(t.transferSent, { txHash: outcome.txHash }));
      await recordTransfer.mutateAsync({ projectId, jobId: created.job.id, txHash: outcome.txHash });
      setMsg(t.transferRecorded);
      navigate('/conversions');
    } catch (err) {
      setMsg(fill(t.transferFailed, { message: err instanceof Error ? err.message : String(err) }));
      setSigning(false);
    }
  };

  return (
    <div className="border-b border-line py-3 last:border-b-0">
      <div className="font-bold wrap-anywhere">{fill(t.balanceTitle, { asset: balance.asset, network: balance.network })}</div>
      <div className="text-sm text-muted wrap-anywhere">{fill(t.balanceWallet, { address: balance.walletAddress })}</div>
      <div className="text-sm text-muted">
        {fill(t.balanceAmounts, { available: availText, asset: balance.asset, raw: rawText })}
      </div>
      {balance.note ? <div className="text-sm text-muted">{balance.note}</div> : null}
      <div className="mt-2 flex flex-wrap items-end gap-2">
        <Input
          aria-label={t.amountAria}
          inputMode="decimal"
          className="w-44"
          placeholder={t.amountPlaceholder}
          value={amount}
          onChange={(e) => setAmount(e.target.value)}
        />
        <Select aria-label={t.percentAria} className="w-36" value={percent} onChange={(e) => setPercent(e.target.value)}>
          <option value="">{t.percentNone}</option>
          <option value="25">25%</option>
          <option value="50">50%</option>
          <option value="100">100%</option>
        </Select>
        <MutationButton
          variant="primary"
          size="sm"
          onClick={onConvert}
        mutation={createJob}
        labels={t.convertAction}>
          {t.convert}
        </MutationButton>
      </div>
      <div role="status">
        {error ? (
          <p role="alert" className="mt-2 font-bold text-danger">
            {error}
          </p>
        ) : null}
        {created ? (
          <>
            <p className="mt-2 text-sm text-muted">{offrampEstimateNote(created.job)}</p>
            <p className="mt-2 text-sm text-muted">{t.signGuidance}</p>
            <div className="mt-2">
              <MutationButton
                variant="primary"
                size="sm"
                onClick={() => void onSign()}
              mutation={{ isPending: signing || recordTransfer.isPending, isSuccess: recordTransfer.isSuccess }}
              labels={t.signAction}>
                {t.sign}
              </MutationButton>
            </div>
          </>
        ) : null}
        {msg ? <p className="mt-2 text-sm text-muted">{msg}</p> : null}
      </div>
    </div>
  );
}

// The connection setup / edit form. The retired form never
// prefilled from the saved connection; it starts empty, and a save
// answers with the saved line or the proposed-change line.
function ConnectionForm({ projectId }: { projectId: string }) {
  const t = text.offramp.wallet;
  const saveConnection = useSaveOfframpConnection();
  const [profile, setProfile] = useState('');
  const [baseUrl, setBaseUrl] = useState('');
  const [apiKeyRef, setApiKeyRef] = useState('');
  const [bankEntry, setBankEntry] = useState('');
  const [bankId, setBankId] = useState('');
  const [currency, setCurrency] = useState('');
  const [sellRule, setSellRule] = useState('market');
  const [floor, setFloor] = useState('');
  const [msg, setMsg] = useState('');

  const onSave = (event: FormEvent) => {
    event.preventDefault();
    if (!projectId) {
      setMsg(t.needProject);
      return;
    }
    saveConnection.mutate(
      {
        projectId,
        body: {
          exchangeProfile: profile.trim(),
          baseUrl: baseUrl.trim(),
          apiKeyRef: apiKeyRef.trim(),
          bankWalletEntryId: bankEntry.trim(),
          exchangeBankId: bankId.trim(),
          fiatCurrency: currency.trim().toUpperCase(),
          sellRule,
          limitFloorRate: floor.trim() || null,
          dailyCapMinor: null,
        },
      },
      mutationMessageCallbacks(setMsg, (res: OfframpConnectionResponse) =>
        res.connection.pendingChange ? t.savedPending : t.saved,
      ),
    );
  };

  return (
    <Panel title={t.formPanelTitle} sub={t.formPanelSub}>
      <form onSubmit={onSave}>
        <FormField label={t.profileLabel}>
          <Input
            name="exchangeProfile"
            required
            placeholder={t.profilePlaceholder}
            value={profile}
            onChange={(e) => setProfile(e.target.value)}
          />
        </FormField>
        <FormField label={t.baseUrlLabel}>
          <Input
            name="baseUrl"
            required
            placeholder={t.baseUrlPlaceholder}
            value={baseUrl}
            onChange={(e) => setBaseUrl(e.target.value)}
          />
        </FormField>
        <FormField label={t.apiKeyRefLabel}>
          <Input
            name="apiKeyRef"
            required
            placeholder={t.apiKeyRefPlaceholder}
            value={apiKeyRef}
            onChange={(e) => setApiKeyRef(e.target.value)}
          />
        </FormField>
        <FormField label={t.bankEntryLabel}>
          <Input
            name="bankWalletEntryId"
            required
            placeholder={t.bankEntryPlaceholder}
            value={bankEntry}
            onChange={(e) => setBankEntry(e.target.value)}
          />
        </FormField>
        <FormField label={t.bankIdLabel}>
          <Input
            name="exchangeBankId"
            required
            placeholder={t.bankIdPlaceholder}
            value={bankId}
            onChange={(e) => setBankId(e.target.value)}
          />
        </FormField>
        <FormField label={t.currencyLabel}>
          <Input
            name="fiatCurrency"
            required
            placeholder={t.currencyPlaceholder}
            value={currency}
            onChange={(e) => setCurrency(e.target.value)}
          />
        </FormField>
        <FormField label={t.sellRuleLabel}>
          <Select name="sellRule" value={sellRule} onChange={(e) => setSellRule(e.target.value)}>
            <option value="market">{t.sellMarket}</option>
            <option value="limit">{t.sellLimit}</option>
          </Select>
        </FormField>
        <FormField label={t.floorLabel}>
          <Input
            name="limitFloorRate"
            placeholder={t.floorPlaceholder}
            value={floor}
            onChange={(e) => setFloor(e.target.value)}
          />
        </FormField>
        <div className="mt-3">
          <MutationButton
          mutation={saveConnection}
          labels={t.saveAction}
            variant="primary"
            type="submit">
            {t.saveConnection}
          </MutationButton>
        </div>
        <p className="mt-2 text-sm text-muted">{t.formNote}</p>
        <p className="mt-2 text-sm text-muted" role="status">
          {msg}
        </p>
      </form>
    </Panel>
  );
}
