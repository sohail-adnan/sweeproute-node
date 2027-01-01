import { useNavigate } from 'react-router-dom';
import { Button } from '../components/ui/button';
import { EmptyState } from '../components/ui/empty-state';
import { ReadState } from '../components/ui/read-state';
import { SkeletonHandoff } from '../components/ui/skeleton';
import { text } from '../config/text';
import { cloudEdition } from '../editions/cloud';
import { useOperators } from '../lib/api/hooks';
import { ListPage } from '../layouts/list-page';
import { CloudOperatorRecord } from './cloud-operator-record';

export function CloudOperatorsPage() {
  const t = text.cloudOperators;
  const operatorsQ = useOperators();
  const navigate = useNavigate();
  const operators = operatorsQ.data?.operators ?? [];
  const detailPath = cloudEdition.pageById('operator-detail').path;

  return (
    <ListPage
      title={t.title}
      sub={t.sub}
      actions={
        <Button variant="primary" onClick={() => navigate(cloudEdition.pageById('operator-create').path)}>
          {t.create.title}
        </Button>
      }
    >
      <SkeletonHandoff loading={operatorsQ.isLoading} loadingLabel={t.loading} rows={3}>
        {operatorsQ.isError ? (
          <ReadState
            status="error"
            loadingText={t.loading}
            loadFailedText={t.loadFailed}
            errorMessage={operatorsQ.error.message}
          />
        ) : operators.length === 0 ? (
          <EmptyState message={t.empty} />
        ) : (
          operators.map((operator) => (
            <CloudOperatorRecord
              key={operator.id}
              operator={operator}
              t={t}
              detailsPath={detailPath.replace(':id', encodeURIComponent(operator.id))}
            />
          ))
        )}
      </SkeletonHandoff>
    </ListPage>
  );
}
