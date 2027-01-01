import { OptionalFeatureError } from '../components/ui/optional-feature-error';
import { StatusBadge } from '../components/ui/badge';
import { EmptyState } from '../components/ui/empty-state';
import { ProjectPicker, useProjectSelection } from '../components/ui/project-picker';
import { fill, text } from '../config/text';
import { ErrorNote } from '../components/ui/error-note';
import { LedgerRow } from '../components/ui/ledger-row';
import { Button, Panel } from '../components/ui';
import { Link } from 'react-router-dom';
import { hasNavPermission, pageById, projectPermissions } from '../config/nav';
import {
  OFFRAMP_STAGE_KEYS,
  fiatMinor,
  offrampEstimateNote,
  offrampFinalNote,
  offrampMoneyLocation,
  offrampStageLabel,
} from '../lib/offramp';
import { RegisteredListPage } from '../layouts/list-page';
import { useOfframpJobs, useRbacMe } from '../lib/api/hooks';
import type { OfframpJob } from '../lib/api/types';
import { formatTokenUnits } from '../lib/utils';
import { OfframpSection } from './risk-operations-sections';

// Conversions (packet F5): the retired pageConversions() — the
// merchant picker (active merchants only, as the retired
// projectSelect() filtered), then one job panel per conversion:
// the seven stage rows with their badges, the money rows the job
// has reached, and the stopped / final / estimate note. The page
// refreshes itself while a conversion is running; the jobs hook
// carries that rule (15 seconds, and a job waiting for its signed
// transfer does not count as running), as the retired page did
// with its own timer. Story N4 re-homes this page (registry story
// tag) and moves its merchant pick into the shared ProjectPicker
// component, which the Wallet registry screen also uses.
// Packet S2 adds the page-head link to Wallet balance: a
// conversion starts from a wallet balance, and that screen's
// back button already lands here — this link makes the pairing
// two-way. Its label is the Wallet balance screen's own panel
// title, the one home of that wording in the text table.
import { LoadingSkeleton } from '../components/ui/skeleton';
export function ConversionsPage() {
  const page = pageById('conversions');
  const t = text.offramp.conversions;
  // The merchant pick is the shared picker (Gate 6 extraction for
  // story N4): the same active-only selection the Wallet registry
  // screen makes, from the one component.
  const { projectsQ, projects, selectedProject, setProjectId } = useProjectSelection();
  const jobsQ = useOfframpJobs(selectedProject || undefined);
  const meQ = useRbacMe();
  const canRead = meQ.isSuccess && hasNavPermission(meQ.data.permissions, { resource: 'fiat', action: 'read' });
  const canUpdate = meQ.isSuccess && hasNavPermission(meQ.data.permissions, { resource: 'fiat', action: 'update' });
  const { canRead: canReadProjects } = projectPermissions(meQ.isSuccess, meQ.data?.permissions);

  return (
    <RegisteredListPage
      page={page}
      actions={
        <Button asChild variant="ghost">
          <Link to={pageById('wallet-balance').path}>{text.offramp.wallet.panelTitle}</Link>
        </Button>
      }
    >
      <Panel title={t.panelTitle} sub={t.panelSub}>
        {projectsQ.isLoading ? (
          <LoadingSkeleton label={text.common.loading} rows={2} />
        ) : projectsQ.isError ? (
          <ErrorNote
            title={text.common.errorTitle}
            body={text.common.errorBody}
            retryLabel={text.common.retry}
            onRetry={() => {
              void projectsQ.refetch();
            }}
          />
        ) : (
          <>
            <ProjectPicker
              label={t.projectLabel}
              noProjectOption={t.noProjectOption}
              noProjectMessage={t.noProject}
              projects={projects}
              value={selectedProject}
              onChange={setProjectId}
            />
            {jobsQ.isLoading ? <LoadingSkeleton label={text.common.loading} rows={2} /> : null}
            {jobsQ.isError ? (
              <OptionalFeatureError error={jobsQ.error} />
            ) : null}
            {jobsQ.data && jobsQ.data.jobs.length === 0 ? <EmptyState message={t.noJobs} /> : null}
            {jobsQ.data?.jobs.map((job) => (
              <div key={job.id} className="mb-4 last:mb-0">
                <h3>
                  {fill(t.jobTitle, {
                    amount: formatTokenUnits(String(job.amountMinor), job.decimals || 6),
                    asset: job.asset,
                    currency: job.fiatCurrency,
                    stage: offrampStageLabel(job.failedStage || job.stage),
                  })}
                </h3>
                <OfframpJobPanel job={job} />
              </div>
            ))}
          </>
        )}
      </Panel>
      {meQ.isError ? (
        <p role="alert">{fill(text.riskOperations.head.loadFailed, { message: meQ.error.message })}</p>
      ) : null}
      <OfframpSection
        canRead={canRead}
        canUpdate={canUpdate}
        canReadProjects={canReadProjects}
        permissionPending={meQ.isLoading}
        permissionError={meQ.isError}
      />
    </RegisteredListPage>
  );
}

// One conversion job (the retired offrampJobPanel()): the stage
// ledger — a stopped job marks its failed stage and keeps the
// stages before it complete — then the money rows, then the note
// for the job's state: the stopped notice with the money's
// location, the final line on completion, the estimate line
// while the job runs.
function OfframpJobPanel({ job }: { job: OfframpJob }) {
  const t = text.offramp;
  const tc = text.offramp.conversions;
  const stageIdx = (OFFRAMP_STAGE_KEYS as readonly string[]).indexOf(job.stage);
  const fiat = (minor: number | null | undefined) =>
    fill(tc.fiatValue, { currency: job.fiatCurrency, amount: fiatMinor(minor) });
  return (
    <div>
      <div>
        {OFFRAMP_STAGE_KEYS.map((key, idx) => {
          let side: 'complete' | 'failed' | 'pending';
          if (job.failedStage) {
            side = key === job.failedStage ? 'failed' : idx < stageIdx ? 'complete' : 'pending';
          } else if (job.stage === 'completed' || idx < stageIdx) {
            side = 'complete';
          } else {
            side = 'pending';
          }
          return (
            <LedgerRow
              key={key}
              label={offrampStageLabel(key)}
              sub={key === job.failedStage ? t.stoppedHere : undefined}
            >
              <StatusBadge status={side} />
            </LedgerRow>
          );
        })}
      </div>
      <div>
        <LedgerRow label={tc.amountRow}>
          {fill(tc.amountValue, {
            amount: formatTokenUnits(String(job.amountMinor), job.decimals || 6),
            asset: job.asset,
            network: job.network,
          })}
        </LedgerRow>
        <LedgerRow label={tc.depositAddressRow}>{job.depositAddress}</LedgerRow>
        {job.transferTxHash ? <LedgerRow label={tc.transferTxRow}>{job.transferTxHash}</LedgerRow> : null}
        {job.exchangeDepositId ? (
          <LedgerRow label={tc.exchangeDepositRow}>{job.exchangeDepositId}</LedgerRow>
        ) : null}
        {job.creditedAmountMinor !== null && job.creditedAmountMinor !== undefined ? (
          <LedgerRow label={tc.creditedRow}>
            {fill(tc.creditedValue, {
              amount: formatTokenUnits(String(job.creditedAmountMinor), job.decimals || 6),
              asset: job.asset,
            })}
          </LedgerRow>
        ) : null}
        {job.sellOrderId ? <LedgerRow label={tc.sellOrderRow}>{job.sellOrderId}</LedgerRow> : null}
        {job.grossFiatMinor !== null && job.grossFiatMinor !== undefined ? (
          <>
            <LedgerRow label={tc.saleGrossRow}>{fiat(job.grossFiatMinor)}</LedgerRow>
            <LedgerRow label={tc.tradingFeeRow}>{fiat(job.tradingFeeFiatMinor)}</LedgerRow>
          </>
        ) : null}
        {job.withdrawalId ? <LedgerRow label={tc.bankPayoutRow}>{job.withdrawalId}</LedgerRow> : null}
        {job.withdrawalFeeFiatMinor !== null && job.withdrawalFeeFiatMinor !== undefined ? (
          <LedgerRow label={tc.withdrawalFeeRow}>{fiat(job.withdrawalFeeFiatMinor)}</LedgerRow>
        ) : null}
      </div>
      {job.failedStage ? (
        <div className="mt-3 rounded-xl border border-line bg-warn-bg p-4">
          {fill(tc.stoppedNote, {
            stage: offrampStageLabel(job.failedStage),
            reason: job.failureReason || tc.noReason,
            location: offrampMoneyLocation(job),
          })}
        </div>
      ) : job.stage === 'completed' ? (
        <p className="mt-3 text-sm text-muted">{offrampFinalNote(job)}</p>
      ) : (
        <p className="mt-3 text-sm text-muted">{offrampEstimateNote(job)}</p>
      )}
    </div>
  );
}
