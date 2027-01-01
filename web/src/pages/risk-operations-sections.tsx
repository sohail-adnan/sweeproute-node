import { useState, type FormEvent, type FormEventHandler, type ReactNode } from 'react';
import {
  ActionButton,
  Button,
  DataTable,
  EmptyState,
  FormField,
  Input,
  LedgerRow,
  Panel,
  PermissionHandoff,
  PermissionQueryHandoff,
  ProjectPicker,
  QueryHandoff,
  TextInputField,
  useProjectSelection,
} from '../components/ui';
import { fill, text } from '../config/text';
import {
  useCreateUnifiedCheckout,
  useOfframpJob,
  useOperatorApproveOfframpChange,
  useOperatorOfframpJobs,
  useSafeProposal,
} from '../lib/api/hooks';
import { formatTokenUnits } from '../lib/utils';
import type { TextInputFieldProps } from '../components/ui/form-field';
import type { PermissionProps } from './risk-operations-page';

// The off-ramp, collector and unified-checkout sections of
// the Risk and operations screen (story N8): the operator's
// read-only conversion oversight with its one write (the
// second approval of a pending connection change), one job's
// project-gated detail read, the Safe proposal for a pending
// collector change, and unified checkout creation in a picked
// project's scope. Every value is rendered exactly as served.

export function RiskOperationsPanel({
  copy,
  children,
}: {
  copy: { title: string; sub: string };
  children: ReactNode;
}) {
  return <Panel title={copy.title} sub={copy.sub}>{children}</Panel>;
}

function useActionFeedback() {
  const [result, setResult] = useState('');
  const [succeeded, setSucceeded] = useState(false);
  const begin = (event: FormEvent) => {
    event.preventDefault();
    setResult('');
    setSucceeded(false);
  };
  return { result, setResult, succeeded, setSucceeded, begin };
}

function MutationButton({
  pending,
  succeeded,
  label,
}: {
  pending: boolean;
  succeeded: boolean;
  label: string;
}) {
  return (
    <ActionButton
      type="submit"
      pending={pending}
      success={succeeded}
      pendingLabel={text.common.loading}
      successLabel={text.riskOperations.head.done}
    >
      {label}
    </ActionButton>
  );
}

function OperationsForm({
  onSubmit,
  fields,
  pending,
  succeeded,
  buttonLabel,
}: {
  onSubmit: FormEventHandler<HTMLFormElement>;
  fields: TextInputFieldProps[];
  pending: boolean;
  succeeded: boolean;
  buttonLabel: string;
}) {
  return (
    <form onSubmit={onSubmit}>
      {fields.map((field) => <TextInputField key={field.label} {...field} />)}
      <MutationButton pending={pending} succeeded={succeeded} label={buttonLabel} />
    </form>
  );
}

function operationField(
  label: string,
  placeholder: string,
  value: string,
  onChange: TextInputFieldProps['onChange'],
  options: Omit<TextInputFieldProps, 'label' | 'placeholder' | 'value' | 'onChange'> = {},
): TextInputFieldProps {
  return { label, placeholder, value, onChange, ...options };
}

function requiredOperationField(
  copy: { label: string; placeholder: string },
  value: string,
  onChange: TextInputFieldProps['onChange'],
): TextInputFieldProps {
  return operationField(copy.label, copy.placeholder, value, onChange, { required: true });
}

function OperationsQuery({
  permission,
  query,
  rows,
  children,
}: Pick<Parameters<typeof PermissionQueryHandoff>[0], 'permission' | 'query' | 'rows' | 'children'>) {
  return (
    <PermissionQueryHandoff
      permission={permission}
      query={query}
      loadFailedText={text.riskOperations.head.loadFailed}
      loadingLabel={text.common.loading}
      rows={rows}
    >
      {children}
    </PermissionQueryHandoff>
  );
}

function OperationsProjectPicker({
  copy,
  projects,
  value,
  onChange,
}: {
  copy: { projectLabel: string; projectPickEmpty: string; noProject: string };
  projects: Parameters<typeof ProjectPicker>[0]['projects'];
  value: string;
  onChange: (projectId: string) => void;
}) {
  return (
    <ProjectPicker
      label={copy.projectLabel}
      noProjectOption={copy.projectPickEmpty}
      noProjectMessage={copy.noProject}
      projects={projects}
      value={value}
      onChange={onChange}
    />
  );
}

export function riskPermissionState(
  pending: boolean,
  permitted: boolean,
  permissionError: boolean,
  deniedMessage: string,
  rows: number,
) {
  return {
    pending,
    permitted,
    permissionError,
    unavailableMessage: text.riskOperations.head.permissionUnavailable,
    deniedMessage,
    loadingLabel: text.common.loading,
    rows,
  };
}

export function OfframpSection(props: {
  canRead: boolean;
  canUpdate: boolean;
  canReadProjects: boolean;
} & PermissionProps) {
  const { canRead, canUpdate, canReadProjects, permissionPending, permissionError } = props;
  const t = text.riskOperations.offramp;
  const head = text.riskOperations.head;
  const jobsQ = useOperatorOfframpJobs(canRead);
  const approve = useOperatorApproveOfframpChange();
  const [connectionId, setConnectionId] = useState('');
  const feedback = useActionFeedback();
  const jobs = jobsQ.data?.jobs ?? [];

  const { projectsQ, projects, selectedProject, setProjectId } = useProjectSelection(canReadProjects);
  const [jobId, setJobId] = useState('');
  const [askedJobId, setAskedJobId] = useState('');
  const jobQ = useOfframpJob(selectedProject, askedJobId);
  const job = jobQ.data?.job;
  const onProjectChange = (projectId: string) => {
    setProjectId(projectId);
    setJobId('');
    setAskedJobId('');
  };

  const onApprove = (event: FormEvent) => {
    event.preventDefault();
    feedback.begin(event);
    approve.mutate(connectionId.trim(), {
      onSuccess: (res) => {
        feedback.setSucceeded(true);
        feedback.setResult(fill(t.approvedResult, { id: res.connection.id, status: res.connection.status }));
      },
      onError: (err) => feedback.setResult(fill(head.actionFailed, { message: err.message })),
    });
  };
  const onReadJob = (event: FormEvent) => {
    event.preventDefault();
    setAskedJobId(jobId.trim());
  };

  return (
    <RiskOperationsPanel copy={t}>
      <OperationsQuery
        permission={riskPermissionState(permissionPending, canRead, permissionError, t.noReadPermission, 2)}
        query={jobsQ}
        rows={3}
      >
        {jobsQ.data ? <DataTable
              columns={[
                {
                  key: 'job',
                  header: t.jobsHeading,
                  render: (row) => fill(t.jobLine, {
                    amount: formatTokenUnits(String(row.amountMinor), row.decimals || 6),
                    asset: row.asset,
                    currency: row.fiatCurrency,
                    stage: row.stage,
                  }) + ' · ' + fill(t.jobProject, { projectId: row.projectId }),
                },
              ]}
              rows={jobs}
              rowKey={(row) => row.id}
              empty={<EmptyState message={t.jobsEmpty} />}
            /> : null}
      </OperationsQuery>
      <h3>{t.approveTitle}</h3>
      <PermissionHandoff {...riskPermissionState(permissionPending, canUpdate, permissionError, t.noUpdatePermission, 1)}>
        <>
          <p className="text-sm text-muted">{t.approveNote}</p>
          <OperationsForm
            onSubmit={onApprove}
            fields={[
              requiredOperationField(
                t.connectionField,
                connectionId,
                (e) => setConnectionId(e.target.value),
              ),
            ]}
            pending={approve.isPending}
            succeeded={feedback.succeeded}
            buttonLabel={t.approveSubmit}
          />
        </>
      </PermissionHandoff>
      {feedback.result ? <p className="text-sm" role="status">{feedback.result}</p> : null}

      <h3>{t.detailTitle}</h3>
      <p className="text-sm text-muted">{t.detailNote}</p>
      <OperationsQuery
        permission={riskPermissionState(permissionPending, canReadProjects, permissionError, t.noProjectReadPermission, 1)}
        query={projectsQ}
        rows={1}
      >
          <OperationsProjectPicker
            copy={t}
            projects={projects}
            value={selectedProject}
            onChange={onProjectChange}
          />
          {selectedProject ? (
            <>
              <form
                onSubmit={onReadJob}
              >
                <FormField label={t.jobField.label}>
                  <Input
                    placeholder={t.jobField.placeholder}
                    required
                    value={jobId}
                    onChange={(e) => setJobId(e.target.value)}
                  />
                </FormField>
                <Button type="submit">{t.detailSubmit}</Button>
              </form>
              {askedJobId ? (
                <>
                  <QueryHandoff
                    query={jobQ}
                    loadFailedText={head.loadFailed}
                    loadingLabel={text.common.loading}
                    rows={1}
                  >
                    {job ? (
                      <div>
                        <LedgerRow label={job.id} sub={fill(t.detailStage, { stage: job.failedStage || job.stage })}>
                          {fill(t.detailWallet, { address: job.walletAddress })}
                        </LedgerRow>
                        <LedgerRow label={fill(t.detailDeposit, { address: job.depositAddress })} />
                      </div>
                    ) : null}
                  </QueryHandoff>
                </>
              ) : null}
            </>
          ) : null}
      </OperationsQuery>
    </RiskOperationsPanel>
  );
}

export function CollectorSection(props: PermissionProps & { canRead: boolean }) {
  const { canRead, permissionPending, permissionError } = props;
  const t = text.riskOperations.collector;
  const head = text.riskOperations.head;
  const proposal = useSafeProposal();
  const [chainId, setChainId] = useState('');
  const feedback = useActionFeedback();

  const onSubmit = (event: FormEvent) => {
    feedback.begin(event);
    proposal.mutate(
      { chainId: Number(chainId) },
      {
        onSuccess: (res) => {
          feedback.setSucceeded(true);
          feedback.setResult(
            fill(t.safeLine, { safe: res.safe }) +
              ' · ' +
              fill(t.chainLine, { chainId: res.chainId }) +
              ' · ' +
              JSON.stringify(res.proposal),
          );
        },
        onError: (err) => feedback.setResult(fill(head.actionFailed, { message: err.message })),
      },
    );
  };

  return (
    <RiskOperationsPanel copy={t}>
      <PermissionHandoff {...riskPermissionState(permissionPending, canRead, permissionError, t.noReadPermission, 1)}>
        <>
          <OperationsForm
            onSubmit={onSubmit}
            fields={[
              operationField(
                t.chainField.label,
                t.chainField.placeholder,
                chainId,
                (e) => setChainId(e.target.value),
                { type: 'number', min: 1, step: 1, required: true },
              ),
            ]}
            pending={proposal.isPending}
            succeeded={feedback.succeeded}
            buttonLabel={t.submit}
          />
          {feedback.result ? <p className="text-sm wrap-anywhere" role="status">{feedback.result}</p> : null}
        </>
      </PermissionHandoff>
    </RiskOperationsPanel>
  );
}

export function UnifiedCheckoutSection(
  props: PermissionProps & { canReadProjects: boolean; canCreateProject: boolean },
) {
  const { canReadProjects, canCreateProject, permissionPending, permissionError } = props;
  const t = text.riskOperations.unifiedCheckout;
  const head = text.riskOperations.head;
  const create = useCreateUnifiedCheckout();
  const { projectsQ, projects, selectedProject, setProjectId } = useProjectSelection(canReadProjects);
  const [paymentId, setPaymentId] = useState('');
  const [fiatInvoiceId, setFiatInvoiceId] = useState('');
  const feedback = useActionFeedback();

  const onSubmit = (event: FormEvent) => {
    event.preventDefault();
    feedback.begin(event);
    create.mutate(
      { projectId: selectedProject, body: { paymentId: paymentId.trim(), fiatInvoiceId: fiatInvoiceId.trim() } },
      {
        onSuccess: (res) => {
          feedback.setSucceeded(true);
          feedback.setResult(fill(t.createdLine, { id: res.id, status: res.status, link: res.checkoutLink }));
        },
        onError: (err) => feedback.setResult(fill(head.actionFailed, { message: err.message })),
      },
    );
  };

  return (
    <RiskOperationsPanel copy={t}>
      <OperationsQuery
        permission={riskPermissionState(permissionPending, canReadProjects, permissionError, t.noProjectReadPermission, 1)}
        query={projectsQ}
        rows={1}
      >
        <>
          <OperationsProjectPicker
            copy={t}
            projects={projects}
            value={selectedProject}
            onChange={setProjectId}
          />
          {selectedProject && !canCreateProject ? (
            <p className="text-sm text-muted">{permissionError ? head.permissionUnavailable : t.noCreatePermission}</p>
          ) : selectedProject ? (
            <OperationsForm
              onSubmit={onSubmit}
              fields={[
                requiredOperationField(
                  t.paymentField,
                  paymentId,
                  (e) => setPaymentId(e.target.value),
                ),
                requiredOperationField(
                  t.fiatField,
                  fiatInvoiceId,
                  (e) => setFiatInvoiceId(e.target.value),
                ),
              ]}
              pending={create.isPending}
              succeeded={feedback.succeeded}
              buttonLabel={t.submit}
            />
          ) : null}
        </>
      </OperationsQuery>
      {feedback.result ? <p className="text-sm wrap-anywhere" role="status">{feedback.result}</p> : null}
    </RiskOperationsPanel>
  );
}
