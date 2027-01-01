import { useState, type ReactNode } from 'react';
import { useProjects } from '../lib/api/hooks';
import { ActionButton, Button } from '../components/ui/button';
import { FormField, Input, Select, SelectField, Textarea } from '../components/ui/form-field';
import { ReadState } from '../components/ui/read-state';
import { text } from '../config/text';

// The field-form machinery every console screen's write forms
// share (Gate 6 extraction, story N6): one field-spec shape, one
// state hook, one body collector, one input renderer, one form
// shell, one refusal line, one project picker. The Fiat rails
// console (story N5) and the Integrations console (story N6)
// each grew a private copy of this machinery; it lives once
// here now and both consoles render through it. Behaviour is
// the behaviour the two copies already had: empty optional
// fields are left out of the body entirely (the handlers refuse
// unknown fields and treat a present-but-empty optional as a
// value), number fields go as numbers, checkboxes as booleans,
// and fixed fields (a rail family's picked scheme) merge in
// first.

export interface FieldSpec {
  name: string;
  label: string;
  placeholder?: string;
  kind?: 'number' | 'textarea' | 'checkbox' | 'password' | 'select';
  optional?: boolean;
  options?: { value: string; label: string }[];
  rows?: number;
}

/** One field spec from its text entry: the name the handler
 *  expects, the label and placeholder the text table holds for
 *  the field, and the control markings that are not a plain text
 *  input. Sections build their spec lists with this instead of
 *  repeating the label plumbing per field. */
export function fieldSpec(
  name: string,
  field: { label: string; placeholder?: string },
  extra?: { kind?: FieldSpec['kind']; optional?: boolean; rows?: number },
): FieldSpec {
  const spec: FieldSpec = { name, label: field.label };
  if (field.placeholder !== undefined) spec.placeholder = field.placeholder;
  if (extra?.kind !== undefined) spec.kind = extra.kind;
  if (extra?.optional !== undefined) spec.optional = extra.optional;
  if (extra?.rows !== undefined) spec.rows = extra.rows;
  return spec;
}

/** One row of a spec table: the field's name, its text entry,
 *  and its control markings when it is not a plain text input. */
export type FieldSpecRow = readonly [
  name: string,
  field: { label: string; placeholder?: string },
  extra?: { kind?: FieldSpec['kind']; optional?: boolean; rows?: number },
];

/** Build one form's field specs from its table of rows, in the
 *  fiat console's specsFor pattern: the section names its
 *  fields once, as a table, instead of repeating a spec object
 *  per field. */
export function specsFrom(rows: readonly FieldSpecRow[]): FieldSpec[] {
  return rows.map(([name, field, extra]) => fieldSpec(name, field, extra));
}

/** Field values as one record with a per-field setter — the
 *  shape every section form keeps its state in. */
export function useFieldValues() {
  const [values, setValues] = useState<Record<string, string>>({});
  const onChange = (name: string, value: string) => setValues((prev) => ({ ...prev, [name]: value }));
  return { values, onChange };
}

/** Collect one form's body from its field specs over any fixed
 *  fields the caller merges in first. */
export function collectBody(
  specs: FieldSpec[],
  values: Record<string, string>,
  fixed: Record<string, unknown> = {},
): Record<string, unknown> {
  const body: Record<string, unknown> = { ...fixed };
  for (const spec of specs) {
    if (spec.kind === 'checkbox') {
      body[spec.name] = values[spec.name] === 'true';
      continue;
    }
    const raw = (values[spec.name] ?? '').trim();
    if (raw === '' && spec.optional) continue;
    body[spec.name] = spec.kind === 'number' ? Number(raw) : raw;
  }
  return body;
}

/** The inputs of one form: one labelled control per field
 *  spec — a checkbox for a boolean field, a select for an
 *  option field, a textarea for a long field, a password input
 *  for a secret field, and a text input for everything else. */
export function FieldInputs({
  specs,
  values,
  onChange,
}: {
  specs: FieldSpec[];
  values: Record<string, string>;
  onChange: (name: string, value: string) => void;
}) {
  return (
    <>
      {specs.map((spec) => (
        <FormField key={spec.name} label={spec.label}>
          {spec.kind === 'checkbox' ? (
            <input
              type="checkbox"
              aria-label={spec.label}
              checked={values[spec.name] === 'true'}
              onChange={(e) => onChange(spec.name, e.target.checked ? 'true' : 'false')}
            />
          ) : spec.kind === 'select' ? (
            <Select
              aria-label={spec.label}
              value={values[spec.name] ?? spec.options?.[0]?.value ?? ''}
              onChange={(e) => onChange(spec.name, e.target.value)}
            >
              {(spec.options ?? []).map((option) => (
                <option key={option.value} value={option.value}>
                  {option.label}
                </option>
              ))}
            </Select>
          ) : spec.kind === 'textarea' ? (
            <Textarea
              aria-label={spec.label}
              placeholder={spec.placeholder}
              value={values[spec.name] ?? ''}
              onChange={(e) => onChange(spec.name, e.target.value)}
              rows={spec.rows}
            />
          ) : (
            <Input
              aria-label={spec.label}
              type={spec.kind === 'password' ? 'password' : undefined}
              placeholder={spec.placeholder}
              value={values[spec.name] ?? ''}
              onChange={(e) => onChange(spec.name, e.target.value)}
            />
          )}
        </FormField>
      ))}
    </>
  );
}

/** One write form: its optional heading and note, its field
 *  inputs, its submit button, and whatever result the caller
 *  renders under it. The caller owns the submit body. */
// Micro-interaction 10 (button to progress): when the caller
// passes its write mutation, the submit button is the shared
// ActionButton — it turns into its own loader while the write is
// pending and draws a checkmark on success. Callers that pass no
// mutation keep the plain submit button, exactly as before.
export interface SpecFormProps {
  title?: string;
  note?: string;
  specs: FieldSpec[];
  fields: ReturnType<typeof useFieldValues>;
  submitLabel: string;
  mutation?: { isPending: boolean; isSuccess: boolean };
  onSubmit: (event: { preventDefault: () => void }) => void;
  children?: ReactNode;
}

export function SpecForm({ title, note, specs, fields, submitLabel, mutation, onSubmit, children }: SpecFormProps) {
  const pending = mutation?.isPending ?? false;
  const success = mutation?.isSuccess ?? false;
  return (
    <>
      {title ? <h3>{title}</h3> : null}
      {note ? <p className="text-sm text-muted">{note}</p> : null}
      <form onSubmit={onSubmit}>
        <FieldInputs specs={specs} values={fields.values} onChange={fields.onChange} />
        {pending || success ? (
          <ActionButton
            type="submit"
            pending={pending}
            success={success}
            pendingLabel={submitLabel}
            successLabel={text.common.done}
          >
            {submitLabel}
          </ActionButton>
        ) : (
          <Button type="submit">{submitLabel}</Button>
        )}
      </form>
      {children}
    </>
  );
}

/** The refusal line of one write: the node's own message,
 *  filled into the calling section's refusal template by the
 *  caller, in the danger style. */
export function ActionRefusal({ line }: { line: string }) {
  return (
    <p role="alert" className="font-bold text-danger">
      {line}
    </p>
  );
}

/** One plain line of served text. */
export function TextLine({ children }: { children: string }) {
  return <p className="text-sm">{children}</p>;
}

/** One muted line of served text. */
export function MutedLine({ children }: { children: string }) {
  return <p className="text-sm text-muted">{children}</p>;
}

/** One labelled select over explicit options, its aria label
 *  the same as its visible label. */
export function OptionSelect({
  label,
  value,
  onChange,
  options,
}: {
  label: string;
  value: string;
  onChange: (value: string) => void;
  options: { value: string; label: string }[];
}) {
  return (
    <SelectField
      label={label}
      aria-label={label}
      value={value}
      onChange={(e) => onChange(e.target.value)}
      options={options}
    />
  );
}

/** The loading / error / content gate every read in these
 *  sections shares: while a read is in flight or failed, the
 *  section shows the state instead of its content. The failure
 *  line is the Fiat rails console's, whose sections built the
 *  gate first. */
export function QueryGate({
  isLoading,
  isError,
  errorMessage,
  loadingText,
  children,
}: {
  isLoading: boolean;
  isError: boolean;
  errorMessage?: string;
  loadingText: string;
  children: ReactNode;
}) {
  if (isLoading) {
    return <p className="text-sm text-muted">{loadingText}</p>;
  }
  if (isError) {
    return (
      <ReadState status="error" loadingText={loadingText} errorMessage={errorMessage} loadFailedText={text.fiatRails.loadFailed} />
    );
  }
  return <>{children}</>;
}

/** The merchant-project picker: an explicit empty first option
 *  (the unpicked, operator-scope state), then one option per
 *  project the caller passes. */
export function ProjectSelect({
  projects,
  value,
  onChange,
  label,
  emptyLabel,
}: {
  projects: { id: string; name: string }[];
  value: string;
  onChange: (value: string) => void;
  label: string;
  emptyLabel: string;
}) {
  return (
    <OptionSelect
      label={label}
      value={value}
      onChange={onChange}
      options={[
        { value: '', label: emptyLabel },
        ...projects.map((project) => ({ value: project.id, label: project.name })),
      ]}
    />
  );
}

/** The projects read every project-scoped section opens with:
 *  the query itself and the active projects it served. */
export function useActiveProjects() {
  const projectsQ = useProjects();
  const projects = (projectsQ.data?.projects ?? []).filter((p) => !p.disabledAt);
  return { projectsQ, projects };
}

/** The project picker behind its read gate: while the projects
 *  read is in flight or failed, the gate shows the state
 *  instead of the picker. */
export function ProjectPickerGate({
  projectsQ,
  projects,
  value,
  onChange,
  label,
  emptyLabel,
}: {
  projectsQ: { isLoading: boolean; isError: boolean; error: { message: string } | null };
  projects: { id: string; name: string }[];
  value: string;
  onChange: (value: string) => void;
  label: string;
  emptyLabel: string;
}) {
  return (
    <QueryGate
      isLoading={projectsQ.isLoading}
      isError={projectsQ.isError}
      errorMessage={projectsQ.error?.message}
      loadingText={text.common.loading}
    >
      <ProjectSelect projects={projects} value={value} onChange={onChange} label={label} emptyLabel={emptyLabel} />
    </QueryGate>
  );
}
