import { useState, type FormEvent } from 'react';
import { Link } from 'react-router-dom';
import { ActionButton, Button, FormField, Input, Panel } from '../components/ui';
import { FormMessage, useFormMessage } from '../components/ui/form-message';
import { PageHead } from '../components/ui/page-head';
import { fill, text } from '../config/text';
import { cloudEdition } from '../editions/cloud';
import { ApiError } from '../lib/api/client';
import { useCreateOperator } from '../lib/api/hooks';
import type { OperatorRecord } from '../lib/api/types';
import { CloudOperatorLinkButton } from './cloud-operator-record';

export function CloudOperatorCreatePage() {
  const t = text.cloudOperators.create;
  const form = t.form;
  const outcome = t.outcome;
  const createOperator = useCreateOperator();
  const [fields, setFields] = useState({ name: '', operatorCollector: '' });
  const [fieldErrors, setFieldErrors] = useState<Record<string, string>>({});
  const [createdOperator, setCreatedOperator] = useState<OperatorRecord | null>(null);
  const { msg, failed, reset, succeed, fail } = useFormMessage();

  const onCreate = (event: FormEvent) => {
    event.preventDefault();
    reset();
    setFieldErrors({});
    setCreatedOperator(null);
    createOperator.mutate(
      { path: '/admin/operators', body: fields },
      {
        onSuccess: (operator) => {
          setCreatedOperator(operator);
          succeed(fill(outcome.created, { id: operator.id }));
        },
        onError: (error) => {
          const errors = error instanceof ApiError ? error.fieldErrors : {};
          setFieldErrors(errors);
          if (Object.keys(errors).length === 0) {
            fail(fill(outcome.failed, { message: error.message }));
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
      <Button asChild variant="ghost" size="sm">
        <Link to={cloudEdition.pageById('operators').path}>{outcome.back}</Link>
      </Button>
      <PageHead title={form.title} sub={form.sub} />
      <Panel title={form.title}>
        <form onSubmit={onCreate}>
          <FormField label={form.nameLabel} error={fieldErrors.name}>
            <Input
              name="name"
              autoComplete="off"
              placeholder={form.namePlaceholder}
              value={fields.name}
              onChange={(event) => {
                setFields((current) => ({ ...current, name: event.target.value }));
                setCreatedOperator(null);
                setFieldErrors({});
                reset();
              }}
            />
          </FormField>
          <FormField label={form.collectorLabel} error={fieldErrors.operatorCollector}>
            <Input
              name="operatorCollector"
              autoComplete="off"
              placeholder={form.collectorPlaceholder}
              value={fields.operatorCollector}
              onChange={(event) => {
                setFields((current) => ({ ...current, operatorCollector: event.target.value }));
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
            pendingLabel={outcome.pending}
            successLabel={outcome.successButton}
          >
            {form.submit}
          </ActionButton>
          <FormMessage msg={msg} failed={failed} />
          {createdOperator ? (
            <div className="mt-3">
              <CloudOperatorLinkButton to={detailPath} label={outcome.open} />
            </div>
          ) : null}
        </form>
      </Panel>
    </>
  );
}
