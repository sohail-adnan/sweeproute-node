import { useState, type FormEvent } from 'react';
import { useNavigate } from 'react-router-dom';
import {
  Button,
  EmptyState,
  LedgerRow,
  Panel,
  ProjectPicker,
  SelectField,
  useProjectSelection,
} from '../components/ui';
import { StatusBadge } from '../components/ui/badge';
import { CHAIN_META, CHAIN_ORDER, chainName, chainOptionLabel } from '../config/chains';
import { pageById } from '../config/nav';
import { fill, text } from '../config/text';
import { RegisteredListPage } from '../layouts/list-page';
import { useCreatePayout, usePayouts } from '../lib/api/hooks';
import type { CreatePayoutRequest, Payout } from '../lib/api/types';
import { formatTokenUnits } from '../lib/utils';
import { collectBody, FieldInputs, MutedLine, specsFrom, useFieldValues } from './form-shared';
import {
  PayoutMutationError,
  PayoutPermissionGate,
  PayoutPrimarySubmit,
  PayoutQueryGate,
  usePayoutPermissions,
} from './payouts-shared';

const TESTNET_CHAINS = CHAIN_ORDER.filter((id) => CHAIN_META[id]?.testnet);

const CREATE_FIELDS = specsFrom([
  ['tokenAddress', text.payouts.create.tokenAddress],
  ['tokenSymbol', text.payouts.create.tokenSymbol],
  ['tokenDecimals', text.payouts.create.tokenDecimals, { kind: 'number' }],
  ['amount', text.payouts.create.amount],
  ['recipientAddress', text.payouts.create.recipientAddress],
  ['idempotencyKey', text.payouts.create.idempotencyKey],
]);

function payoutDetailUrl(payout: Payout): string {
  const path = pageById('payout-detail').path.replace(':id', encodeURIComponent(payout.id));
  return `${path}?projectId=${encodeURIComponent(payout.projectId)}`;
}

export function PayoutsPage() {
  const page = pageById('payouts');
  const t = text.payouts.list;
  const navigate = useNavigate();
  const { meQ, canRead, canCreate, canReadProjects } = usePayoutPermissions();
  const { projectsQ, projects, selectedProject, setProjectId } = useProjectSelection(canReadProjects);
  const payoutsQ = usePayouts(selectedProject || undefined, canRead && Boolean(selectedProject));

  return (
    <RegisteredListPage page={page}>
      <Panel title={t.panelTitle} sub={t.panelSub}>
        <PayoutQueryGate
          permitted={canReadProjects}
          meQ={meQ}
          deniedMessage={t.noProjectReadPermission}
          loadFailedText={t.loadFailed}
          query={projectsQ}
          rows={2}
        >
          <ProjectPicker
            label={t.projectLabel}
            noProjectOption={t.noProjectOption}
            noProjectMessage={t.noProject}
            projects={projects}
            value={selectedProject}
            onChange={setProjectId}
          />
        </PayoutQueryGate>

        {selectedProject ? (
          <PayoutQueryGate
            permitted={canRead}
            meQ={meQ}
            deniedMessage={t.noReadPermission}
            loadFailedText={t.loadFailed}
            query={payoutsQ}
            rows={3}
          >
            {payoutsQ.data ? (
              <>
                <MutedLine>{fill(t.countLine, { count: payoutsQ.data.count })}</MutedLine>
                {payoutsQ.data.payouts.length === 0 ? <EmptyState message={t.empty} /> : null}
                {payoutsQ.data.payouts.map((payout) => (
                  <div key={payout.id} className="border-b border-line py-3 last:border-b-0">
                    <LedgerRow
                      label={fill(t.rowTitle, {
                        amount: formatTokenUnits(payout.amount, payout.tokenDecimals),
                        symbol: payout.tokenSymbol,
                        chain: chainName(payout.chainId),
                      })}
                    >
                      <StatusBadge status={payout.status} />
                    </LedgerRow>
                    <div className="mt-1 flex flex-wrap items-center justify-between gap-2">
                      <MutedLine>{fill(t.rowRecipient, { recipient: payout.recipientChecksum })}</MutedLine>
                      <Button size="sm" onClick={() => navigate(payoutDetailUrl(payout))}>
                        {t.viewDetail}
                      </Button>
                    </div>
                  </div>
                ))}
              </>
            ) : null}
          </PayoutQueryGate>
        ) : null}
      </Panel>

      <CreatePayoutPanel
        projectId={selectedProject}
        canCreate={canCreate}
        permissionPending={meQ.isLoading}
        permissionError={meQ.isError}
        permissionErrorMessage={meQ.error?.message}
        onOpenPayout={(payout) => navigate(payoutDetailUrl(payout))}
      />
    </RegisteredListPage>
  );
}

function CreatePayoutPanel({
  projectId,
  canCreate,
  permissionPending,
  permissionError,
  permissionErrorMessage,
  onOpenPayout,
}: {
  projectId: string;
  canCreate: boolean;
  permissionPending: boolean;
  permissionError: boolean;
  permissionErrorMessage?: string;
  onOpenPayout: (payout: Payout) => void;
}) {
  const t = text.payouts.create;
  const createM = useCreatePayout();
  const [chainId, setChainId] = useState(String(TESTNET_CHAINS[0] ?? 84532));
  const { values, onChange } = useFieldValues();
  const [createdPayout, setCreatedPayout] = useState<Payout | null>(null);

  const onSubmit = (event: FormEvent) => {
    event.preventDefault();
    if (!projectId) return;
    setCreatedPayout(null);
    const body = collectBody(CREATE_FIELDS, values, {
      projectId,
      chainId: Number(chainId),
    }) as unknown as CreatePayoutRequest;
    createM.mutate(body, {
      onSuccess: (payout) => setCreatedPayout(payout),
    });
  };

  return (
    <Panel title={t.panelTitle} sub={t.panelSub}>
      <PayoutPermissionGate
        permitted={canCreate}
        pending={permissionPending}
        permissionError={permissionError}
        errorTemplate={t.failed}
        errorMessage={permissionErrorMessage}
        deniedMessage={t.noCreatePermission}
        rows={3}
      >
        {!projectId ? (
          <EmptyState message={text.payouts.list.noProject} />
        ) : (
          <form onSubmit={onSubmit}>
            <SelectField
              label={t.chainLabel}
              name="chainId"
              value={chainId}
              onChange={(e) => setChainId(e.target.value)}
              options={TESTNET_CHAINS.map((id) => ({
                value: String(id),
                label: chainOptionLabel(id),
              }))}
            />
            <FieldInputs specs={CREATE_FIELDS} values={values} onChange={onChange} />
            <div className="mt-4 flex flex-wrap items-center gap-3">
              <PayoutPrimarySubmit
                pending={createM.isPending}
                success={createM.isSuccess && Boolean(createdPayout)}
                pendingLabel={t.submitting}
                successLabel={t.submit}
                label={t.submit}
              />
            </div>
            <PayoutMutationError
              isError={createM.isError}
              loadFailedText={t.failed}
              errorMessage={createM.error?.message}
            />
            {createdPayout ? (
              <div className="mt-3 flex flex-wrap items-center justify-between gap-2">
                <p className="text-sm font-bold text-ok">{fill(t.created, { id: createdPayout.id })}</p>
                <Button size="sm" onClick={() => onOpenPayout(createdPayout)}>
                  {text.payouts.list.viewDetail}
                </Button>
              </div>
            ) : null}
          </form>
        )}
      </PayoutPermissionGate>
    </Panel>
  );
}
