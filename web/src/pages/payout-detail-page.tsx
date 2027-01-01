import { useState, type FormEvent } from 'react';
import { useNavigate, useParams, useSearchParams } from 'react-router-dom';
import {
  ActionButton,
  EmptyState,
  LedgerRow,
  Panel,
  ProjectPicker,
  QueryHandoff,
  TextInputField,
  useProjectSelection,
} from '../components/ui';
import { StatusBadge } from '../components/ui/badge';
import { chainName } from '../config/chains';
import { pageById } from '../config/nav';
import { fill, text } from '../config/text';
import {
  useApprovePayout,
  useIssuePayoutOtp,
  usePayout,
  useSubmitPayout,
} from '../lib/api/hooks';
import type { IssuePayoutOtpResponse, Payout } from '../lib/api/types';
import { formatTokenUnits } from '../lib/utils';
import { MutedLine } from './form-shared';
import {
  PayoutDetailShell,
  PayoutLifecycleStep,
  PayoutPermissionGate,
  PayoutPrimarySubmit,
  usePayoutPermissions,
} from './payouts-shared';

function formatTimestamp(value: string | null): string {
  if (!value) return text.common.unavailable;
  return new Date(value).toLocaleString();
}

export function PayoutDetailPage() {
  const { id = '' } = useParams<{ id: string }>();
  const [searchParams, setSearchParams] = useSearchParams();
  const navigate = useNavigate();
  const t = text.payouts.detail;
  const queryProjectId = searchParams.get('projectId') ?? '';

  const { meQ, canRead, canUpdate, canApprove, canReadProjects } = usePayoutPermissions();
  const { projects, selectedProject, setProjectId } = useProjectSelection(canReadProjects && !queryProjectId);

  const effectiveProjectId = queryProjectId || selectedProject;
  const payoutQ = usePayout(id, effectiveProjectId || undefined, canRead && Boolean(effectiveProjectId));
  const payout = payoutQ.data;

  return (
    <PayoutDetailShell
      title={t.title}
      sub={t.sub}
      backLabel={t.back}
      onBack={() => navigate(pageById('payouts').path)}
    >
      {!queryProjectId && canReadProjects ? (
        <Panel>
          <ProjectPicker
            label={text.payouts.list.projectLabel}
            noProjectOption={text.payouts.list.noProjectOption}
            noProjectMessage={t.missingProject}
            projects={projects}
            value={selectedProject}
            onChange={(next) => {
              setProjectId(next);
              setSearchParams(next ? { projectId: next } : {});
            }}
          />
        </Panel>
      ) : null}

      <Panel title={t.panelTitle} sub={t.panelSub}>
        {!effectiveProjectId ? (
          <EmptyState message={t.missingProject} />
        ) : (
          <PayoutPermissionGate
            permitted={canRead}
            pending={meQ.isLoading}
            permissionError={meQ.isError}
            errorTemplate={t.loadFailed}
            errorMessage={meQ.error?.message}
            deniedMessage={text.payouts.list.noReadPermission}
            rows={4}
          >
            <QueryHandoff
              query={payoutQ}
              loadFailedText={t.loadFailed}
              loadingLabel={text.common.loading}
              rows={4}
            >
              {payout ? <PayoutRecordRows payout={payout} /> : null}
            </QueryHandoff>
          </PayoutPermissionGate>
        )}
      </Panel>

      {payout && effectiveProjectId ? (
        <PayoutLifecyclePanel
          payout={payout}
          projectId={effectiveProjectId}
          canUpdate={canUpdate}
          canApprove={canApprove}
          permissionPending={meQ.isLoading}
          permissionError={meQ.isError}
          permissionErrorMessage={meQ.error?.message}
        />
      ) : null}
    </PayoutDetailShell>
  );
}

function PayoutRecordRows({ payout }: { payout: Payout }) {
  const f = text.payouts.detail.fields;
  const formattedAmount = formatTokenUnits(payout.amount, payout.tokenDecimals);
  return (
    <div>
      <LedgerRow label={f.id}>{payout.id}</LedgerRow>
      <LedgerRow label={f.status}>
        <StatusBadge status={payout.status} />
      </LedgerRow>
      <LedgerRow label={f.chain}>{chainName(payout.chainId)}</LedgerRow>
      <LedgerRow label={f.amount}>{`${formattedAmount} ${payout.tokenSymbol}`}</LedgerRow>
      <LedgerRow label={f.tokenAddress}>{payout.tokenAddress}</LedgerRow>
      <LedgerRow label={f.tokenDecimals}>{String(payout.tokenDecimals)}</LedgerRow>
      <LedgerRow label={f.recipientChecksum}>{payout.recipientChecksum}</LedgerRow>
      <LedgerRow label={f.makerUserId}>{payout.makerUserId}</LedgerRow>
      <LedgerRow label={f.approverUserId}>{payout.approverUserId ?? text.common.unavailable}</LedgerRow>
      <LedgerRow label={f.idempotencyKey}>{payout.idempotencyKey}</LedgerRow>
      <LedgerRow label={f.txHash}>{payout.txHash ?? text.common.unavailable}</LedgerRow>
      <LedgerRow label={f.createdAt}>{formatTimestamp(payout.createdAt)}</LedgerRow>
      <LedgerRow label={f.approvedAt}>{formatTimestamp(payout.approvedAt)}</LedgerRow>
      <LedgerRow label={f.updatedAt}>{formatTimestamp(payout.updatedAt)}</LedgerRow>
    </div>
  );
}

function PayoutLifecyclePanel({
  payout,
  projectId,
  canUpdate,
  canApprove,
  permissionPending,
  permissionError,
  permissionErrorMessage,
}: {
  payout: Payout;
  projectId: string;
  canUpdate: boolean;
  canApprove: boolean;
  permissionPending: boolean;
  permissionError: boolean;
  permissionErrorMessage?: string;
}) {
  const t = text.payouts.detail.lifecycle;
  const otpM = useIssuePayoutOtp(payout.id);
  const approveM = useApprovePayout(payout.id);
  const submitM = useSubmitPayout(payout.id);
  const [issuedOtp, setIssuedOtp] = useState<IssuePayoutOtpResponse | null>(null);
  const [otpCode, setOtpCode] = useState('');
  const [approvedNow, setApprovedNow] = useState(false);

  const isDraft = payout.status === 'draft';
  const isApproved = payout.status === 'approved';

  const onIssueOtp = () => {
    setIssuedOtp(null);
    otpM.mutate(
      { projectId },
      {
        onSuccess: (res) => {
          setIssuedOtp(res);
          if (res.otpCode) setOtpCode(res.otpCode);
        },
      },
    );
  };

  const onApprove = (event: FormEvent) => {
    event.preventDefault();
    setApprovedNow(false);
    approveM.mutate(
      { projectId, otpCode: otpCode.trim() },
      { onSuccess: () => setApprovedNow(true) },
    );
  };

  const onSubmitPayout = () => {
    submitM.mutate({ projectId });
  };

  const stepProps = (
    step: { title: string; failed: string; noPermission: string; note?: string },
    permitted: boolean,
    mutation: { isError: boolean; error: { message: string } | null },
  ) => ({
    title: step.title,
    note: step.note,
    permitted,
    pending: permissionPending,
    permissionError,
    errorTemplate: step.failed,
    permissionErrorMessage,
    deniedMessage: step.noPermission,
    mutationError: mutation.isError,
    mutationErrorMessage: mutation.error?.message,
  });

  return (
    <Panel title={t.panelTitle} sub={t.panelSub}>
      <div className="space-y-6">
        <PayoutLifecycleStep {...stepProps(t.otp, canUpdate, otpM)}>
          <div className="mt-2">
            <ActionButton
              type="button"
              disabled={!isDraft}
              pending={otpM.isPending}
              success={otpM.isSuccess && Boolean(issuedOtp)}
              pendingLabel={t.otp.pending}
              successLabel={t.otp.success}
              onClick={onIssueOtp}
            >
              {t.otp.action}
            </ActionButton>
          </div>
          {issuedOtp ? (
            <div className="mt-2 space-y-1">
              <MutedLine>
                {fill(t.otp.issued, {
                  expiresAt: formatTimestamp(issuedOtp.expiresAt),
                  delivery: issuedOtp.delivery,
                })}
              </MutedLine>
              {issuedOtp.otpCode ? <p className="text-sm font-bold">{fill(t.otp.devCode, { code: issuedOtp.otpCode })}</p> : null}
            </div>
          ) : null}
        </PayoutLifecycleStep>

        <PayoutLifecycleStep {...stepProps(t.approve, canApprove, approveM)}>
          <form onSubmit={onApprove} className="mt-2">
            <TextInputField
              label={t.approve.otpCode.label}
              name="otpCode"
              required
              disabled={!isDraft}
              placeholder={t.approve.otpCode.placeholder}
              value={otpCode}
              onChange={(e) => setOtpCode(e.target.value)}
            />
            <PayoutPrimarySubmit
              disabled={!isDraft || !otpCode.trim()}
              pending={approveM.isPending}
              success={approveM.isSuccess && approvedNow}
              pendingLabel={t.approve.pending}
              successLabel={t.approve.success}
              label={t.approve.action}
            />
          </form>
          {approvedNow ? <p className="mt-2 text-sm font-bold text-ok">{t.approve.approvedOk}</p> : null}
        </PayoutLifecycleStep>

        <PayoutLifecycleStep {...stepProps(t.submit, canUpdate, submitM)}>
          <div className="mt-2">
            <ActionButton
              type="button"
              disabled={!isApproved}
              pending={submitM.isPending}
              success={submitM.isSuccess}
              pendingLabel={t.submit.pending}
              successLabel={t.submit.success}
              onClick={onSubmitPayout}
            >
              {t.submit.action}
            </ActionButton>
          </div>
        </PayoutLifecycleStep>
      </div>
    </Panel>
  );
}
