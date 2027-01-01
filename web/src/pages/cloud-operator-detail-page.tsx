import { useNavigate, useParams } from 'react-router-dom';
import { EmptyState, Panel } from '../components/ui';
import { text } from '../config/text';
import { cloudEdition } from '../editions/cloud';
import { useOperators } from '../lib/api/hooks';
import { DetailPage } from '../layouts/detail-page';
import {
  CloudOperatorRecord,
  CloudOperatorsReadState,
} from './cloud-operator-record';

export function CloudOperatorDetailPage() {
  const { id = '' } = useParams<{ id: string }>();
  const navigate = useNavigate();
  const t = text.cloudOperators;
  const fields = t.fields;
  const list = t.list;
  const detail = t.detail;
  const operatorsQ = useOperators();
  const operator = operatorsQ.data?.operators.find((candidate) => candidate.id === id);

  return (
    <DetailPage
      title={detail.title}
      sub={detail.sub}
      backLabel={detail.back}
      onBack={() => navigate(cloudEdition.pageById('operators').path)}
    >
      <Panel>
        <p className="mb-3 text-sm text-muted">{detail.sourceNote}</p>
        <CloudOperatorsReadState
          loading={operatorsQ.isLoading}
          isError={operatorsQ.isError}
          errorMessage={operatorsQ.error?.message}
          loadingLabel={list.loading}
          loadFailedText={detail.loadFailed}
          rows={3}
        >
          {operator ? (
            <CloudOperatorRecord operator={operator} t={fields} />
          ) : (
            <EmptyState message={detail.notFound} />
          )}
        </CloudOperatorsReadState>
      </Panel>
    </DetailPage>
  );
}
