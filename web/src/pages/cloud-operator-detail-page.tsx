import { useNavigate, useParams } from 'react-router-dom';
import { EmptyState } from '../components/ui/empty-state';
import { Panel } from '../components/ui/panel';
import { ReadState } from '../components/ui/read-state';
import { SkeletonHandoff } from '../components/ui/skeleton';
import { text } from '../config/text';
import { cloudEdition } from '../editions/cloud';
import { useOperators } from '../lib/api/hooks';
import { DetailPage } from '../layouts/detail-page';
import { CloudOperatorRecord } from './cloud-operator-record';

export function CloudOperatorDetailPage() {
  const { id = '' } = useParams<{ id: string }>();
  const navigate = useNavigate();
  const t = text.cloudOperators;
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
        <SkeletonHandoff loading={operatorsQ.isLoading} loadingLabel={t.loading} rows={3}>
          {operatorsQ.isError ? (
            <ReadState
              status="error"
              loadingText={t.loading}
              loadFailedText={detail.loadFailed}
              errorMessage={operatorsQ.error.message}
            />
          ) : operator ? (
            <CloudOperatorRecord operator={operator} t={t} />
          ) : (
            <EmptyState message={detail.notFound} />
          )}
        </SkeletonHandoff>
      </Panel>
    </DetailPage>
  );
}
