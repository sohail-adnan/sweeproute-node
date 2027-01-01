import { useNavigate } from 'react-router-dom';
import * as ui from '../components/ui';
import { text } from '../config/text';
import { cloudEdition } from '../editions/cloud';
import { useOperators } from '../lib/api/hooks';
import { ListPage } from '../layouts/list-page';
import { CloudOperatorRecord, CloudOperatorsReadState } from './cloud-operator-record';

export function CloudOperatorsPage() {
  const t = text.cloudOperators;
  const list = t.list;
  const operatorsQ = useOperators();
  const navigate = useNavigate();
  const operators = operatorsQ.data?.operators ?? [];
  const detailPath = cloudEdition.pageById('operator-detail').path;

  return (
    <ListPage
      title={list.title}
      sub={list.sub}
      actions={
        <ui.Button variant="primary" onClick={() => navigate(cloudEdition.pageById('operator-create').path)}>
          {t.create.form.title}
        </ui.Button>
      }
    >
      <CloudOperatorsReadState
        loading={operatorsQ.isLoading}
        isError={operatorsQ.isError}
        errorMessage={operatorsQ.error?.message}
        loadingLabel={list.loading}
        loadFailedText={list.loadFailed}
        rows={3}
      >
        {operators.length === 0 ? (
          <ui.EmptyState message={list.empty} />
        ) : (
          operators.map((operator) => (
            <CloudOperatorRecord
              key={operator.id}
              operator={operator}
              t={t.fields}
              detailsPath={detailPath.replace(':id', encodeURIComponent(operator.id))}
            />
          ))
        )}
      </CloudOperatorsReadState>
    </ListPage>
  );
}
