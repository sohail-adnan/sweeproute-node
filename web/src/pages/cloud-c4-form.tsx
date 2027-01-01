import { useState, type InputHTMLAttributes } from 'react';
import { ActionButton } from '../components/ui/button';
import { FormMessage } from '../components/ui/form-message';
import { TextInputField } from '../components/ui/form-field';

export function useCloudC4TextForm<T extends Record<string, string>>(initial: T) {
  const [form, setForm] = useState(initial);
  const updateField = (key: keyof T, value: string) => {
    setForm((current) => ({ ...current, [key]: value }));
  };
  return { form, updateField };
}

export interface CloudC4FieldProps {
  label: string;
  name: string;
  value: string | number;
  onValueChange: (value: string) => void;
  type?: InputHTMLAttributes<HTMLInputElement>['type'];
  step?: string;
  required?: boolean;
  placeholder?: string;
}

export function CloudC4Field({ onValueChange, ...props }: CloudC4FieldProps) {
  return <TextInputField {...props} onChange={(event) => onValueChange(event.target.value)} />;
}

export function CloudC4NumberField(props: Omit<CloudC4FieldProps, 'type' | 'step'>) {
  return <CloudC4Field {...props} type="number" step="any" />;
}

interface CloudC4FieldsProps<T extends Record<string, string | number>> {
  names: readonly (keyof T)[];
  values: T;
  labels: { [K in keyof T]: string };
  numericFields?: readonly (keyof T)[];
  onValueChange: (name: keyof T, value: string) => void;
}

export function CloudC4Fields<T extends Record<string, string | number>>({
  names,
  values,
  labels,
  numericFields = [],
  onValueChange,
}: CloudC4FieldsProps<T>) {
  return (
    <>
      {names.map((name) => {
        const props = {
          key: String(name),
          label: labels[name],
          name: String(name),
          required: true,
          value: values[name],
          onValueChange: (value: string) => onValueChange(name, value),
        };
        return numericFields.includes(name) ? (
          <CloudC4NumberField {...props} />
        ) : (
          <CloudC4Field {...props} />
        );
      })}
    </>
  );
}

type CloudC4FieldValue = string | number;

function renderCloudC4Field(
  numeric: boolean,
  label: string,
  name: string,
  value: CloudC4FieldValue,
  onValueChange: (value: string) => void,
  required: boolean,
) {
  const Field = numeric ? CloudC4NumberField : CloudC4Field;
  return (
    <Field label={label} name={name} required={required} value={value} onValueChange={onValueChange} />
  );
}

export function cloudC4Field(
  label: string,
  name: string,
  value: CloudC4FieldValue,
  onValueChange: (value: string) => void,
  required = true,
) {
  return renderCloudC4Field(false, label, name, value, onValueChange, required);
}

export function cloudC4NumberField(
  label: string,
  name: string,
  value: CloudC4FieldValue,
  onValueChange: (value: string) => void,
  required = true,
) {
  return renderCloudC4Field(true, label, name, value, onValueChange, required);
}

interface CloudC4FormActionLabels {
  submit: string;
  submitting: string;
  savedButton: string;
}

interface CloudC4SubmissionState {
  submitSucceeded: boolean;
  message: string;
  failed: boolean;
}

interface CloudC4FormActionsProps {
  pending: boolean;
  submission: CloudC4SubmissionState;
  labels: CloudC4FormActionLabels;
}

export function CloudC4FormActions({
  pending,
  submission,
  labels,
}: CloudC4FormActionsProps) {
  return (
    <>
      <ActionButton
        type="submit"
        variant="primary"
        pending={pending}
        success={submission.submitSucceeded}
        pendingLabel={labels.submitting}
        successLabel={labels.savedButton}
      >
        {labels.submit}
      </ActionButton>
      <FormMessage msg={submission.message} failed={submission.failed} />
    </>
  );
}

export function useCloudC4WriteCallbacks<T>(
  commit: (response: T) => void,
  successMessage: (response: T) => string,
) {
  const [submitSucceeded, setSubmitSucceeded] = useState(false);
  const [message, setMessage] = useState('');
  const [failed, setFailed] = useState(false);

  const begin = () => {
    setSubmitSucceeded(false);
    setMessage('');
    setFailed(false);
  };

  return {
    submitSucceeded,
    message,
    failed,
    begin,
    callbacks: {
      onSuccess: (response: T) => {
        commit(response);
        setSubmitSucceeded(true);
        setFailed(false);
        setMessage(successMessage(response));
      },
      onError: (error: Error) => {
        setSubmitSucceeded(false);
        setFailed(true);
        setMessage(error.message);
      },
    },
  };
}
