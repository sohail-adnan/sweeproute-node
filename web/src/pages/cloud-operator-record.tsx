import { Link } from 'react-router-dom';
import type { ReactNode } from 'react';
import {
  Button,
  LedgerRows,
  Panel,
} from '../components/ui';
import { ReadState } from '../components/ui/read-state';
import { SkeletonHandoff } from '../components/ui/skeleton';
import { fill, text } from '../config/text';
import type { OperatorRecord } from '../lib/api/types';

type CloudOperatorFieldsText = typeof text.cloudOperators.fields;

export function CloudOperatorRecord({
  operator,
  t,
  detailsPath,
}: {
  operator: OperatorRecord;
  t: CloudOperatorFieldsText;
  detailsPath?: string;
}) {
  return (
    <Panel title={operator.name} sub={fill(t.idLine, { id: operator.id })}>
      <LedgerRows
        rows={[
          { label: t.collector, value: operator.operatorCollector },
          { label: t.status, value: operator.status },
          { label: t.policyEpoch, value: String(operator.policyEpoch) },
          { label: t.createdAt, value: operator.createdAt },
        ]}
      />
      {detailsPath ? (
        <div className="mt-3">
          <CloudOperatorLinkButton to={detailsPath} label={t.view} />
        </div>
      ) : null}
    </Panel>
  );
}

export function CloudOperatorLinkButton({ to, label }: { to: string; label: string }) {
  return (
    <Button asChild size="sm">
      <Link to={to}>{label}</Link>
    </Button>
  );
}

export function CloudOperatorsReadState({
  loading,
  isError,
  errorMessage,
  loadingLabel,
  loadFailedText,
  rows,
  children,
}: {
  loading: boolean;
  isError: boolean;
  errorMessage?: string;
  loadingLabel: string;
  loadFailedText: string;
  rows: number;
  children: ReactNode;
}) {
  return (
    <SkeletonHandoff loading={loading} loadingLabel={loadingLabel} rows={rows}>
      {isError ? (
        <ReadState
          status="error"
          loadingText={loadingLabel}
          loadFailedText={loadFailedText}
          errorMessage={errorMessage}
        />
      ) : children}
    </SkeletonHandoff>
  );
}
