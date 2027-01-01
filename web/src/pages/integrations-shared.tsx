import { Fragment, type ReactNode } from 'react';
import { fill, text } from '../config/text';
import { ServedFields, readStatus } from './fiat-rails-shared';
import type { FieldSpec } from './form-shared';
import {
  ActionRefusal,
  ProjectSelect,
  SpecForm,
  collectBody,
  useFieldValues,
} from './form-shared';
import { SectionState } from './wallet-registry-shared';

// Shared pieces of the Integrations console (story N6). The
// field-form machinery — field specs, the values hook, the body
// collector, the form shell, the project picker — is the one
// shared set in form-shared, which the Fiat rails console also
// renders through; this module adds only what is specific to
// this console: the read-state line bound to this console's
// texts, the post form that collects a spec body, and the
// project picker bound to this console's labels. The read gate,
// the served-fields renderer and the section state come from
// the shared screens' own modules (fiat-rails-shared and
// wallet-registry-shared) — one copy each, reused, never cloned.

export { RowShell, ServedFields } from './fiat-rails-shared';
export { collectBody, useFieldValues };
export {
  FieldInputs as IntegrationFields,
  SpecForm as IntegrationForm,
  fieldSpec,
  type FieldSpec,
} from './form-shared';

/** The read state of one integrations section: the shared
 *  section state with this console's load-failure line. A
 *  later console reusing the shape (Channels, story N7)
 *  passes its own load-failure line; the integrations console
 *  keeps its own by default. */
export function QuerySectionState({
  query,
  isEmpty,
  emptyMessage,
  loadFailedText = text.integrations.loadFailed,
}: {
  query: { isLoading: boolean; isError: boolean; error: { message: string } | null };
  isEmpty: boolean;
  emptyMessage: string;
  loadFailedText?: string;
}) {
  return (
    <SectionState
      status={readStatus(query)}
      errorMessage={query.error?.message}
      isEmpty={isEmpty}
      emptyMessage={emptyMessage}
      loadFailedText={loadFailedText}
    />
  );
}

/** One headed read list: its heading, its read state, and one
 *  rendered row per served item. The row itself is the
 *  caller's, through the render callback. */
export function SectionList<T extends { id: string }>({
  title,
  query,
  items,
  emptyMessage,
  renderRow,
}: {
  title: string;
  query: { isLoading: boolean; isError: boolean; error: { message: string } | null };
  items: readonly T[];
  emptyMessage: string;
  renderRow: (item: T) => ReactNode;
}) {
  return (
    <>
      <SectionListHead title={title} query={query} isEmpty={items.length === 0} emptyMessage={emptyMessage} />
      {items.map((item) => (
        <Fragment key={item.id}>{renderRow(item)}</Fragment>
      ))}
    </>
  );
}

/** One headed read list's head: its heading and its read
 *  state. The rows are the caller's, rendered under it. */
export function SectionListHead({
  title,
  query,
  isEmpty,
  emptyMessage,
}: {
  title: string;
  query: { isLoading: boolean; isError: boolean; error: { message: string } | null };
  isEmpty: boolean;
  emptyMessage: string;
}) {
  return (
    <>
      <h3>{title}</h3>
      <QuerySectionState query={query} isEmpty={isEmpty} emptyMessage={emptyMessage} />
    </>
  );
}

/** One action's answer line: the message the caller composed
 *  from the node's answer (its new state, or its refusal with
 *  the node's own message), and nothing before the first
 *  answer. */
export function ResultLine({ message }: { message: string }) {
  return message ? <p className="text-sm">{message}</p> : null;
}

/** The served-fields result of one write: the mutation result
 *  line wrapping the answer rendered field by field, as served. */
export function ServedResult({
  isError,
  errorMessage,
  data,
}: {
  isError: boolean;
  errorMessage?: string;
  data: unknown;
}) {
  return (
    <MutationResult isError={isError} errorMessage={errorMessage} hasData={Boolean(data)}>
      {data ? <ServedFields value={data as Record<string, unknown>} /> : null}
    </MutationResult>
  );
}

/** The answer line of one section write: the node's own refusal
 *  message when the write failed, otherwise the caller's served
 *  result. Nothing renders before the first answer. */
export function MutationResult({
  isError,
  errorMessage,
  hasData,
  children,
}: {
  isError: boolean;
  errorMessage?: string;
  hasData: boolean;
  children: ReactNode;
}) {
  const t = text.integrations;
  if (!isError && !hasData) return null;
  return isError ? (
    <ActionRefusal line={fill(t.actionFailed, { message: errorMessage ?? '' })} />
  ) : (
    <>{children}</>
  );
}

/** One section write whose body is its field specs collected:
 *  the form shell, the spec body, the named route, and the
 *  mutation result line. Writes whose body is not a plain spec
 *  collection keep the bare IntegrationForm and build their own. */
export function SpecPostForm<Res, Req>({
  title,
  note,
  specs,
  fields,
  submitLabel,
  mutation,
  path,
  children,
}: {
  title?: string;
  note?: string;
  specs: FieldSpec[];
  fields: ReturnType<typeof useFieldValues>;
  submitLabel: string;
  mutation: {
    mutate: (call: { path: string; body?: Req }) => void;
    isError: boolean;
    error: { message: string } | null;
    data: Res | undefined;
  };
  path: string;
  children: ReactNode;
}) {
  return (
    <SpecForm
      title={title}
      note={note}
      specs={specs}
      fields={fields}
      submitLabel={submitLabel}
      onSubmit={(event) => {
        event.preventDefault();
        mutation.mutate({ path, body: collectBody(specs, fields.values) as unknown as Req });
      }}
    >
      <MutationResult isError={mutation.isError} errorMessage={mutation.error?.message} hasData={Boolean(mutation.data)}>
        {children}
      </MutationResult>
    </SpecForm>
  );
}

/** The merchant-project picker the project-scoped sections
 *  share, with this console's labels: an explicit empty first
 *  option, then one option per active project the node serves. */
export function ProjectPicker({
  projects,
  value,
  onChange,
}: {
  projects: { id: string; name: string }[];
  value: string;
  onChange: (value: string) => void;
}) {
  const t = text.integrations;
  return (
    <ProjectSelect projects={projects} value={value} onChange={onChange} label={t.projectLabel} emptyLabel={t.projectPickEmpty} />
  );
}
