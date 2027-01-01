import { useState, type FormEvent } from 'react';
import { DataTable, type DataColumn } from '../components/ui/data-table';
import { EmptyState } from '../components/ui/empty-state';
import { PageHead } from '../components/ui/page-head';
import { Panel } from '../components/ui/panel';
import { SkeletonHandoff } from '../components/ui/skeleton';
import { fill, text } from '../config/text';
import { useDeployments, useUpsertDeployment } from '../lib/api/hooks';
import type { FactoryDeploymentRecord, UpsertDeploymentRequest } from '../lib/api/types';
import {
  CloudC4Fields,
  CloudC4FormActions,
  useCloudC4TextForm,
  useCloudC4WriteCallbacks,
} from './cloud-c4-form';

const EMPTY_FORM = {
  chainId: '',
  factoryAddress: '',
  initCodeHash: '',
  feePolicySigner: '',
  platformCollector: '',
};

const DEPLOYMENT_FIELDS = ['chainId', 'factoryAddress', 'initCodeHash', 'feePolicySigner', 'platformCollector'] as const;

export function CloudDeploymentsPage() {
  const t = text.cloudDeployments;
  const deploymentsQ = useDeployments();
  const upsert = useUpsertDeployment();
  const { form, updateField } = useCloudC4TextForm(EMPTY_FORM);
  const [storedRow, setStoredRow] = useState<FactoryDeploymentRecord>();
  const submission = useCloudC4WriteCallbacks(
    (response: { deployment: FactoryDeploymentRecord }) => setStoredRow(response.deployment),
    (response: { deployment: FactoryDeploymentRecord }) =>
      fill(t.saved, { chainId: response.deployment.chainId }),
  );

  const columns: DataColumn<FactoryDeploymentRecord>[] = (
    ['chainId', 'factoryAddress', 'initCodeHash', 'feePolicySigner', 'platformCollector', 'deployedAt'] as const
  ).map((key) => ({
    key,
    header: t[key],
    // Long served values (addresses, the init code hash) wrap
    // anywhere, as the standard .wrap-anywhere utility prescribes
    // (see ChannelsReadTable) — otherwise the table's minimum
    // content width overflows a phone.
    render: (row) => <span className="wrap-anywhere">{String(row[key])}</span>,
  }));

  const onSubmit = (event: FormEvent) => {
    event.preventDefault();
    submission.begin();
    const body: UpsertDeploymentRequest = {
      chainId: Number(form.chainId),
      factoryAddress: form.factoryAddress,
      initCodeHash: form.initCodeHash,
      feePolicySigner: form.feePolicySigner,
      platformCollector: form.platformCollector,
    };
    upsert.mutate({ path: '/admin/deployments', body }, submission.callbacks);
  };

  const deployments = deploymentsQ.data?.deployments ?? [];

  return (
    <>
      <PageHead title={t.title} sub={t.sub} />
      <Panel title={t.listTitle}>
        {deploymentsQ.isError ? (
          <p role="alert" className="font-bold text-danger">
            {deploymentsQ.error.message}
          </p>
        ) : null}
        <SkeletonHandoff loading={deploymentsQ.isLoading} loadingLabel={t.loading} rows={3}>
          {deploymentsQ.isError ? null : (
            <div className="wrap-anywhere">
              <DataTable
                columns={columns}
                rows={deployments}
                rowKey={(row) => String(row.chainId)}
                empty={<EmptyState message={t.empty} />}
              />
            </div>
          )}
        </SkeletonHandoff>
      </Panel>
      <Panel title={t.updateTitle} sub={t.updateSub}>
        <form onSubmit={onSubmit}>
          <CloudC4Fields
            names={DEPLOYMENT_FIELDS}
            values={form}
            labels={t}
            numericFields={['chainId']}
            onValueChange={updateField}
          />
          <CloudC4FormActions
            pending={upsert.isPending}
            submission={submission}
            labels={t}
          />
        </form>
      </Panel>
      {storedRow ? (
        <Panel title={t.storedTitle}>
          <div className="wrap-anywhere">
            <DataTable columns={columns} rows={[storedRow]} rowKey={(row) => String(row.chainId)} />
          </div>
        </Panel>
      ) : null}
    </>
  );
}
