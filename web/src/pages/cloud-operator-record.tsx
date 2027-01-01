import { Link } from 'react-router-dom';
import { Button } from '../components/ui/button';
import { LedgerRow } from '../components/ui/ledger-row';
import { Panel } from '../components/ui/panel';
import { fill, text } from '../config/text';
import type { OperatorRecord } from '../lib/api/types';

type CloudOperatorsText = typeof text.cloudOperators;

export function CloudOperatorRecord({
  operator,
  t,
  detailsPath,
}: {
  operator: OperatorRecord;
  t: CloudOperatorsText;
  detailsPath?: string;
}) {
  return (
    <Panel title={operator.name} sub={fill(t.idLine, { id: operator.id })}>
      <LedgerRow label={t.collector}>{operator.operatorCollector}</LedgerRow>
      <LedgerRow label={t.status}>{operator.status}</LedgerRow>
      <LedgerRow label={t.policyEpoch}>{String(operator.policyEpoch)}</LedgerRow>
      <LedgerRow label={t.createdAt}>{operator.createdAt}</LedgerRow>
      {detailsPath ? (
        <div className="mt-3">
          <Button asChild size="sm">
            <Link to={detailsPath}>{t.view}</Link>
          </Button>
        </div>
      ) : null}
    </Panel>
  );
}
