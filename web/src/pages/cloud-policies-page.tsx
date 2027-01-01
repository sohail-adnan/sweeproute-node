import { useState, type FormEvent } from 'react';
import { Button, EmptyState, LedgerRow, PageHead, Panel, SkeletonHandoff } from '../components/ui';
import { fill, text } from '../config/text';
import { useFeePolicy, useUpsertFeePolicy } from '../lib/api/hooks';
import type { FeePolicy, UpsertFeePolicyRequest } from '../lib/api/types';
import {
  CloudC4Field,
  CloudC4Fields,
  CloudC4FormActions,
  cloudC4Field,
  cloudC4NumberField,
  useCloudC4WriteCallbacks,
} from './cloud-c4-form';

function PolicyDetails({ policy }: { policy: FeePolicy }) {
  const t = text.cloudPolicies;
  const fields: Array<[string, string | number]> = [
    [t.chainId, policy.chainId],
    [t.operatorCollector, policy.operatorCollector],
    [t.recipient, policy.recipient],
    [t.flatFeeUsdMicros, policy.flatFeeUsdMicros],
    [t.platformFeeBps, policy.platformFeeBps],
    [t.operatorFeeBps, policy.operatorFeeBps],
    [t.epoch, policy.epoch],
  ];
  return (
    <div>
      {fields.map(([label, value]) => (
        <LedgerRow key={label} label={label}>
          {value}
        </LedgerRow>
      ))}
    </div>
  );
}

type NumericPolicyField = 'chainId' | 'flatFeeUsdMicros' | 'platformFeeBps' | 'operatorFeeBps' | 'epoch';

const POLICY_FIELDS = [
  'chainId',
  'operatorCollector',
  'recipient',
  'flatFeeUsdMicros',
  'platformFeeBps',
  'operatorFeeBps',
  'epoch',
] as const satisfies readonly (keyof FeePolicy)[];

const NUMERIC_POLICY_FIELDS: readonly NumericPolicyField[] = [
  'chainId',
  'flatFeeUsdMicros',
  'platformFeeBps',
  'operatorFeeBps',
  'epoch',
];

export function CloudPoliciesPage() {
  const t = text.cloudPolicies;
  const [lookup, setLookup] = useState({ chainId: '', operatorCollector: '' });
  const [chainId, setChainId] = useState('');
  const [operatorCollector, setOperatorCollector] = useState('');
  const policyQ = useFeePolicy(chainId, operatorCollector);
  const upsert = useUpsertFeePolicy();
  const [editPolicy, setEditPolicy] = useState<FeePolicy>();
  const [savedPolicy, setSavedPolicy] = useState<FeePolicy>();
  const [previousDaySettledVolumeUsdMicros, setPreviousDaySettledVolumeUsdMicros] = useState('');
  const [reason, setReason] = useState('');
  const submission = useCloudC4WriteCallbacks(
    (response: { policy: FeePolicy }) => {
      setSavedPolicy(response.policy);
      setEditPolicy(response.policy);
    },
    (response: { policy: FeePolicy }) =>
      fill(t.saved, { chainId: response.policy.chainId, epoch: response.policy.epoch }),
  );

  const servedPolicy = savedPolicy ?? policyQ.data?.policy;
  const policyForEdit = editPolicy ?? policyQ.data?.policy;

  const onLookup = (event: FormEvent) => {
    event.preventDefault();
    submission.begin();
    setSavedPolicy(undefined);
    setEditPolicy(undefined);
    setPreviousDaySettledVolumeUsdMicros('');
    setReason('');
    setChainId(lookup.chainId.trim());
    setOperatorCollector(lookup.operatorCollector.trim());
  };

  const updatePolicyNumber = (key: NumericPolicyField, value: string) => {
    const current = editPolicy ?? policyQ.data?.policy;
    if (current) setEditPolicy({ ...current, [key]: Number(value) });
  };

  const updatePolicyAddress = (key: 'operatorCollector' | 'recipient', value: string) => {
    const current = editPolicy ?? policyQ.data?.policy;
    if (current) setEditPolicy({ ...current, [key]: value });
  };

  const updatePolicyField = (key: keyof FeePolicy, value: string) => {
    switch (key) {
      case 'chainId':
      case 'flatFeeUsdMicros':
      case 'platformFeeBps':
      case 'operatorFeeBps':
      case 'epoch':
        updatePolicyNumber(key, value);
        break;
      case 'operatorCollector':
      case 'recipient':
        updatePolicyAddress(key, value);
        break;
    }
  };

  const onSubmit = (policy: FeePolicy) => (event: FormEvent) => {
    event.preventDefault();
    submission.begin();
    const body: UpsertFeePolicyRequest = {
      policy,
      previousDaySettledVolumeUsdMicros:
        previousDaySettledVolumeUsdMicros === ''
          ? null
          : Number(previousDaySettledVolumeUsdMicros),
      reason,
    };
    upsert.mutate(body, submission.callbacks);
  };

  return (
    <>
      <PageHead title={t.title} sub={t.sub} />
      <Panel title={t.lookupTitle}>
        <form onSubmit={onLookup}>
          <CloudC4Field
            label={t.chainId}
            name="lookupChainId"
            required
            value={lookup.chainId}
            onValueChange={(value) => setLookup((current) => ({ ...current, chainId: value }))}
          />
          <CloudC4Field
            label={t.operatorCollector}
            name="lookupOperatorCollector"
            required
            value={lookup.operatorCollector}
            onValueChange={(value) =>
              setLookup((current) => ({ ...current, operatorCollector: value }))
            }
          />
          <Button type="submit" variant="primary">
            {t.lookup}
          </Button>
        </form>
      </Panel>
      <Panel title={t.policyTitle}>
        {policyQ.isError ? (
          <p role="alert" className="font-bold text-danger">
            {policyQ.error.message}
          </p>
        ) : null}
        <SkeletonHandoff
          loading={Boolean(chainId && operatorCollector && policyQ.isLoading)}
          loadingLabel={t.loading}
          rows={2}
        >
          {policyQ.isError ? null : servedPolicy ? (
            <PolicyDetails policy={servedPolicy} />
          ) : (
            <EmptyState message={t.prompt} />
          )}
        </SkeletonHandoff>
      </Panel>
      {servedPolicy && policyForEdit ? (
        <Panel title={t.updateTitle} sub={t.updateSub}>
          <form onSubmit={onSubmit(policyForEdit)}>
            <CloudC4Fields
              names={POLICY_FIELDS}
              values={policyForEdit}
              labels={t}
              numericFields={NUMERIC_POLICY_FIELDS}
              onValueChange={(name, value) => updatePolicyField(name as keyof FeePolicy, value)}
            />
            {cloudC4NumberField(
              t.previousDaySettledVolumeUsdMicros,
              'previousDaySettledVolumeUsdMicros',
              previousDaySettledVolumeUsdMicros,
              setPreviousDaySettledVolumeUsdMicros,
              false,
            )}
            {cloudC4Field(t.reason, 'reason', reason, setReason)}
            <CloudC4FormActions
              pending={upsert.isPending}
              submission={submission}
              labels={t}
            />
          </form>
        </Panel>
      ) : null}
    </>
  );
}
