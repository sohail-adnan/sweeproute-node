import { useState, type FormEvent } from 'react';
import { useNavigate } from 'react-router-dom';
import { ActionButton, Button } from '../components/ui/button';
import { FormField, Input } from '../components/ui/form-field';
import { FormMessage, useFormMessage } from '../components/ui/form-message';
import { PageHead } from '../components/ui/page-head';
import { Panel } from '../components/ui/panel';
import { fill, text } from '../config/text';
import { cloudEdition } from '../editions/cloud';
import { ApiError } from '../lib/api/client';
import { useCreateOperator } from '../lib/api/hooks';
import type { OperatorRecord } from '../lib/api/types';

export function CloudOperatorCreatePage() {
  const t = text.cloudOperators;
  const createOperator = useCreateOperator();
  const navigate = useNavigate();
  const [name, setName] = useState('');
  const [operatorCollector, setOperatorCollector] = useState('');
  const [fieldErrors, setFieldErrors] = useState<Record<string, string>>({});
  const [createdOperator, setCreatedOperator] = useState<OperatorRecord | null>(null);
  const { msg, failed, reset, succeed, fail } = useFormMessage();

  const onCreate = (event: FormEvent) => {
    event.preventDefault();
    reset();
    setFieldErrors({});
    setCreatedOperator(null);
    createOperator.mutate(
      { name, operatorCollector },
      {
        onSuccess: (operator) => {
          setCreatedOperator(operator);
          succeed(fill(t.create.created, { id: operator.id }));
        },
        onError: (error) => {
          const errors = error instanceof ApiError ? error.fieldErrors : {};
          setFieldErrors(errors);
          if (Object.keys(errors).length === 0) {
            fail(fill(t.create.failed, { message: error.message }));
          }
        },
      },
    );
  };

  const detailPath = cloudEdition
    .pageById('operator-detail')
    .path.replace(':id', encodeURIComponent(createdOperator?.id ?? ''));

  return (
    <>
      <Button variant="ghost" size="sm" onClick={() => navigate(cloudEdition.pageById('operators').path)}>
        {t.create.back}
      </Button>
      <PageHead title={t.create.title} sub={t.create.sub} />
      <Panel title={t.create.title}>
        <form onSubmit={onCreate}>
          <FormField label={t.create.nameLabel} error={fieldErrors.name}>
            <Input
              name="name"
              autoComplete="off"
              placeholder={t.create.namePlaceholder}
              value={name}
              onChange={(event) => {
                setName(event.target.value);
                setCreatedOperator(null);
                setFieldErrors({});
                reset();
              }}
            />
          </FormField>
          <FormField label={t.create.collectorLabel} error={fieldErrors.operatorCollector}>
            <Input
              name="operatorCollector"
              autoComplete="off"
              placeholder={t.create.collectorPlaceholder}
              value={operatorCollector}
              onChange={(event) => {
                setOperatorCollector(event.target.value);
                setCreatedOperator(null);
                setFieldErrors({});
                reset();
              }}
            />
          </FormField>
          <ActionButton
            type="submit"
            variant="primary"
            pending={createOperator.isPending}
            success={createdOperator !== null}
            pendingLabel={t.create.pending}
            successLabel={t.create.successButton}
          >
            {t.create.submit}
          </ActionButton>
          <FormMessage msg={msg} failed={failed} />
          {createdOperator ? (
            <div className="mt-3">
              <Button variant="ghost" onClick={() => navigate(detailPath)}>
                {t.create.open}
              </Button>
            </div>
          ) : null}
        </form>
      </Panel>
    </>
  );
}
