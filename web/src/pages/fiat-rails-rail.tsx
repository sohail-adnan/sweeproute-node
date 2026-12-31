import { useState, type ReactNode } from 'react';
import { Button } from '../components/ui/button';
import { FormField, Input, Select, Textarea } from '../components/ui/form-field';
import { Panel } from '../components/ui/panel';
import { ReadState } from '../components/ui/read-state';
import { fill, text } from '../config/text';
import {
  fiatRailPaths,
  gulfBankTermsPath,
  sepaMatchPath,
  sepaVerifyPath,
  useFiatRailInfo,
  useFiatRailPost,
  type FiatRailId,
  type FiatScope,
} from '../lib/api/hooks';
import type {
  FiatRailBody,
  FiatRailInfo,
  FiatRailInstruction,
  FiatRailPayment,
  FiatRailRegistration,
  FiatSepaMatchRequest,
  FiatSepaMatchResult,
} from '../lib/api/types';
import { InstructionView, MutedLine, PaymentView, ServedFields, readStatus } from './fiat-rails-shared';

// One rail family's panel of the Fiat rails console (story N5).
// Every family runs this one panel: the family's served info (its
// fee realities and confirmation sources), its account register
// form, its instruction build form, and — where the family's
// routes have them — the claim and confirm forms, all bound to the
// family's routes in the picked scope through the one path table
// in the fiat-rails hooks. The forms differ per family because the
// handlers' bodies differ (each handler refuses unknown fields);
// the field lists below are those bodies, field for field. SEPA
// instead carries its verify form and the statement-match form,
// and Gulf carries its bank-terms form. Results render exactly as
// served: a payment through PaymentView (whose fee_owed rule is
// pinned), an instruction through InstructionView, anything else
// field by field.

type SubmitEvent = { preventDefault: () => void };

interface FieldSpec {
  name: string;
  label: string;
  kind?: 'number' | 'select' | 'textarea';
  options?: { value: string; label: string }[];
  rows?: number;
  optional?: boolean;
}

const F: Record<string, string> = {
  ...text.fiatRails.accountFieldLabels,
  ...text.fiatRails.instructionFieldLabels,
  ...text.fiatRails.merchantFieldLabels,
  ...text.fiatRails.extraFieldLabels,
  ...text.fiatRails.lastFieldLabels,
  ...text.fiatRails.recipientFieldLabels,
};

function optionsOf(record: Record<string, string>): { value: string; label: string }[] {
  return Object.entries(record).map(([value, label]) => ({ value, label }));
}

const EUROPE_RAILS = optionsOf(text.fiatRails.europe.rails);
const EMVCO_RAILS = optionsOf(text.fiatRails.emvco.rails);
const GULF_RAILS = optionsOf(text.fiatRails.gulf.rails);

interface FormSpec {
  fields: string[];
  optional?: readonly string[];
  numbers?: readonly string[];
  selects?: Record<string, { value: string; label: string }[]>;
}

/** Expand one compact form description into field specs: every
 *  field's label is the central text entry of the same name, and
 *  the optional, number and select markings ride alongside the
 *  field list instead of repeating a spec object per field. */
function specsFor(form: FormSpec): FieldSpec[] {
  const labels = F as Record<string, string>;
  return form.fields.map((name) => ({
    name,
    label: labels[name],
    ...(form.optional?.includes(name) ? { optional: true } : {}),
    ...(form.numbers?.includes(name) ? { kind: 'number' as const } : {}),
    ...(form.selects?.[name] ? { kind: 'select' as const, options: form.selects[name] } : {}),
  }));
}

const REGISTER_FORMS: Record<FiatRailId, FormSpec> = {
  sepa: { fields: ['iban', 'holderName', 'bic'], optional: ['bic'] },
  emvco: { fields: ['accountId'] },
  khqr: {
    fields: ['accountId', 'kind', 'merchantId', 'acquiringBank', 'currency'],
    optional: ['merchantId', 'acquiringBank'],
    selects: {
      kind: Object.entries(text.fiatRails.khqrKinds).map(([value, label]) => ({ value, label })),
      currency: Object.entries(text.fiatRails.khqrCurrencies).map(([value, label]) => ({ value, label })),
    },
  },
  europe: {
    fields: [
      'iban',
      'bic',
      'recipientName',
      'beneficiaryName',
      'currency',
      'recipientId',
      'accountNrb',
      'recipientStreet',
      'recipientCity',
      'purposeCode',
    ],
    optional: [
      'iban',
      'bic',
      'recipientName',
      'beneficiaryName',
      'currency',
      'recipientId',
      'accountNrb',
      'recipientStreet',
      'recipientCity',
      'purposeCode',
    ],
  },
  spei: { fields: ['clabe', 'beneficiaryName'] },
  egypt: { fields: ['addressForm', 'addressValue', 'beneficiaryName'] },
  gulf: { fields: ['addressForm', 'addressValue', 'beneficiaryName'] },
};

const BUILD_FORMS: Record<FiatRailId, FormSpec> = {
  sepa: { fields: ['iban', 'amountMinor', 'invoiceId'], numbers: ['amountMinor'] },
  emvco: {
    fields: ['invoiceId', 'merchantName', 'merchantCity', 'amountMinor', 'bankBin', 'fxRateRef'],
    optional: ['amountMinor', 'bankBin', 'fxRateRef'],
    numbers: ['amountMinor'],
  },
  khqr: {
    fields: ['invoiceId', 'merchantName', 'merchantCity', 'amountMinor', 'fxRateRef'],
    optional: ['amountMinor', 'fxRateRef'],
    numbers: ['amountMinor'],
  },
  europe: {
    fields: ['invoiceId', 'amountText', 'reference', 'fxRateRef'],
    optional: ['amountText', 'fxRateRef'],
  },
  spei: { fields: ['invoiceId', 'amountText', 'fxRateRef'], optional: ['fxRateRef'] },
  egypt: { fields: ['invoiceId', 'amountText', 'fxRateRef'], optional: ['fxRateRef'] },
  gulf: {
    fields: ['invoiceId', 'amountText', 'purpose', 'fxRateRef'],
    optional: ['purpose', 'fxRateRef'],
  },
};

/** Collect one form's body from its field specs: empty optional
 *  fields are left out entirely (the handlers refuse unknown
 *  fields and treat a present-but-empty optional as a value), and
 *  number fields go as numbers. Extra fixed fields (the picked
 *  scheme of the rail-in-body families) merge in first. */
function collectBody(specs: FieldSpec[], values: Record<string, string>, fixed: FiatRailBody): FiatRailBody {
  const body: FiatRailBody = { ...fixed };
  for (const spec of specs) {
    const raw = (values[spec.name] ?? '').trim();
    if (raw === '' && spec.optional) continue;
    body[spec.name] = spec.kind === 'number' ? Number(raw) : raw;
  }
  return body;
}

function FieldInputs({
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
          {spec.kind === 'select' ? (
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
              value={values[spec.name] ?? ''}
              onChange={(e) => onChange(spec.name, e.target.value)}
              rows={spec.rows}
            />
          ) : (
            <Input
              aria-label={spec.label}
              value={values[spec.name] ?? ''}
              onChange={(e) => onChange(spec.name, e.target.value)}
            />
          )}
        </FormField>
      ))}
    </>
  );
}

function useFieldValues() {
  const [values, setValues] = useState<Record<string, string>>({});
  const onChange = (name: string, value: string) => setValues((prev) => ({ ...prev, [name]: value }));
  return { values, onChange };
}

interface RailPost {
  mutate: (call: { path: string; body?: FiatRailBody }) => void;
  isError: boolean;
  error: { message: string } | null;
  data: FiatRailPayment | FiatRailInstruction | FiatRailRegistration | undefined;
}

/** One rail action: its heading, an optional note, its field
 *  inputs, its submit button and the served result. Every action
 *  form of every family renders through this one shape. */
function RailActionForm({
  title,
  note,
  specs,
  fields,
  submitLabel,
  post,
  onSubmit,
}: {
  title: string;
  note?: string;
  specs: FieldSpec[];
  fields: ReturnType<typeof useFieldValues>;
  submitLabel: string;
  post: RailPost;
  onSubmit: (event: SubmitEvent) => void;
}) {
  return (
    <>
      <h3>{title}</h3>
      {note ? <p className="text-sm text-muted">{note}</p> : null}
      <form onSubmit={onSubmit}>
        <FieldInputs specs={specs} values={fields.values} onChange={fields.onChange} />
        <Button type="submit">{submitLabel}</Button>
      </form>
      <ActionResult isError={post.isError} errorMessage={post.error?.message} data={post.data} />
    </>
  );
}

/** The answer of one rail write, rendered as served: a payment
 *  through the pinned payment view, an instruction through the
 *  instruction view, anything else field by field; a refusal with
 *  the node's own message. */
function ActionResult({
  isError,
  errorMessage,
  data,
}: {
  isError: boolean;
  errorMessage?: string;
  data: FiatRailPayment | FiatRailInstruction | FiatRailRegistration | undefined;
}) {
  const t = text.fiatRails;
  if (isError) {
    return (
      <p role="alert" className="font-bold text-danger">
        {fill(t.actionFailed, { message: errorMessage ?? '' })}
      </p>
    );
  }
  if (!data) return null;
  if ('state' in data && 'invoiceId' in data) {
    return <PaymentView payment={data as FiatRailPayment} />;
  }
  if ('payload' in data || 'instruction' in data) {
    return <InstructionView instruction={data as FiatRailInstruction} />;
  }
  return <ServedFields value={data as Record<string, unknown>} />;
}

/** One scheme picker (the Europe pack, the EMVCo schemes, the Gulf
 *  rails): the same labelled select over the family's served wire
 *  names, rendered once here for all three. */
function RailPicker({
  label,
  options,
  value,
  onChange,
}: {
  label: string;
  options: { value: string; label: string }[];
  value: string;
  onChange: (value: string) => void;
}) {
  return (
    <FormField label={label}>
      <Select aria-label={label} value={value} onChange={(e) => onChange(e.target.value)}>
        {options.map((option) => (
          <option key={option.value} value={option.value}>
            {option.label}
          </option>
        ))}
      </Select>
    </FormField>
  );
}

/** The served info sentences of one rail, in serving order: the
 *  confirmation source, the claim source, the automatic
 *  confirmation source and the automatic-confirmation flag, each
 *  only when the node served it. */
function infoLines(info: FiatRailInfo): string[] {
  const t = text.fiatRails.rail.info;
  const lines: string[] = [];
  if (info.confirmationSource) {
    lines.push(fill(t.confirmation, { source: info.confirmationSource }));
  }
  if (info.claimSource) {
    lines.push(fill(t.claimSource, { source: info.claimSource }));
  }
  if (info.automaticConfirmationSource) {
    lines.push(fill(t.confirmation, { source: info.automaticConfirmationSource }));
  }
  if (info.automaticConfirmation !== undefined) {
    lines.push(fill(t.automatic, { state: info.automaticConfirmation ? t.yes : t.no }));
  }
  return lines;
}

export function RailPanel({ rail, scope }: { rail: FiatRailId; scope: FiatScope }) {
  const t = text.fiatRails;
  const infoQ = useFiatRailInfo(rail);
  const [europeRail, setEuropeRail] = useState(EUROPE_RAILS[0].value);
  const [emvcoRail, setEmvcoRail] = useState(EMVCO_RAILS[0].value);
  const [gulfRail, setGulfRail] = useState(GULF_RAILS[0].value);
  const paths = fiatRailPaths(rail, scope, europeRail);
  const railBody: FiatRailBody = rail === 'emvco' ? { rail: emvcoRail } : rail === 'gulf' ? { rail: gulfRail } : {};

  const register = useFieldValues();
  const build = useFieldValues();
  const claim = useFieldValues();
  const confirm = useFieldValues();
  const registerPost = useFiatRailPost<FiatRailRegistration>();
  const buildPost = useFiatRailPost<FiatRailInstruction>();
  const claimPost = useFiatRailPost<FiatRailPayment>();
  const confirmPost = useFiatRailPost<FiatRailPayment>();

  const submit =
    (post: RailPost, path: string, body: FiatRailBody) =>
    (event: SubmitEvent) => {
      event.preventDefault();
      post.mutate({ path, body });
    };

  const info = infoQ.data;
  return (
    <Panel title={t.families[rail]}>
      <ReadState
        status={readStatus(infoQ)}
        loadingText={text.common.loading}
        loadFailedText={t.loadFailed}
        errorMessage={infoQ.error?.message}
      />
      {info ? (
        <div>
          {(info.rails ?? (info.rail ? [{ rail: info.rail, feeReality: info.feeReality ?? '' }] : [])).map((entry) => (
            <p key={entry.rail} className="text-sm text-muted">
              {fill(t.rail.info.feeReality, { feeReality: entry.feeReality })}
              {entry.displayName ? ' · ' + entry.displayName : ''}
              {entry.currency ? ' · ' + entry.currency : ''}
            </p>
          ))}
          {infoLines(info).map((line) => (
            <MutedLine key={line}>{line}</MutedLine>
          ))}
          {(info.parked ?? []).map((parked) => (
            <p key={parked.rail} className="text-sm text-muted">
              {fill(t.rail.info.parked, { rail: parked.rail, country: parked.country, reason: parked.reason })}
            </p>
          ))}
        </div>
      ) : null}

      {[
        { forRail: 'europe' as const, label: t.europe.railLabel, options: EUROPE_RAILS, value: europeRail, onChange: setEuropeRail },
        { forRail: 'emvco' as const, label: t.emvco.railLabel, options: EMVCO_RAILS, value: emvcoRail, onChange: setEmvcoRail },
        { forRail: 'gulf' as const, label: t.gulf.railLabel, options: GULF_RAILS, value: gulfRail, onChange: setGulfRail },
      ]
        .filter((picker) => picker.forRail === rail)
        .map((picker) => (
          <RailPicker
            key={picker.forRail}
            label={picker.label}
            options={picker.options}
            value={picker.value}
            onChange={picker.onChange}
          />
        ))}

      {[
        { form: REGISTER_FORMS[rail], fields: register, post: registerPost, path: paths.accounts, title: t.rail.actions.register.title, submitLabel: t.rail.actions.register.submit },
        { form: BUILD_FORMS[rail], fields: build, post: buildPost, path: paths.build, title: t.rail.actions.build.title, submitLabel: t.rail.actions.build.submit },
      ].map((entry) => (
        <RailActionForm
          key={entry.title}
          title={entry.title}
          specs={specsFor(entry.form)}
          fields={entry.fields}
          submitLabel={entry.submitLabel}
          post={entry.post}
          onSubmit={submit(entry.post, entry.path, collectBody(specsFor(entry.form), entry.fields.values, railBody))}
        />
      ))}
      {rail !== 'sepa' && scope === 'operator' ? (
        <RailActionForm
          title={t.rail.actions.claim.title}
          note={t.rail.claimNote}
          specs={[
            { name: 'invoiceId', label: F.invoiceId },
            { name: 'payerReference', label: F.payerReference },
          ]}
          fields={claim}
          submitLabel={t.rail.actions.claim.submit}
          post={claimPost}
          onSubmit={submit(claimPost, paths.claim(claim.values.invoiceId ?? ''), {
            payerReference: claim.values.payerReference ?? '',
          })}
        />
      ) : null}
      {rail !== 'sepa' ? (
        <RailActionForm
          title={t.rail.actions.confirm.title}
          specs={[{ name: 'invoiceId', label: F.invoiceId }]}
          fields={confirm}
          submitLabel={t.rail.actions.confirm.submit}
          post={confirmPost}
          onSubmit={submit(confirmPost, paths.confirm(confirm.values.invoiceId ?? ''), {})}
        />
      ) : null}

      {rail === 'sepa' && scope === 'operator' ? <SepaVerify /> : null}
      {rail === 'sepa' ? <SepaMatch scope={scope} /> : null}
      {rail === 'gulf' ? <GulfBankTerms scope={scope} rail={gulfRail} /> : null}
    </Panel>
  );
}

function SepaVerify() {
  const t = text.fiatRails;
  const fields = useFieldValues();
  const post = useFiatRailPost<FiatRailRegistration>();
  return (
    <RailActionForm
      title={t.sepa.verify.title}
      note={t.sepa.verify.note}
      specs={[{ name: 'iban', label: t.sepa.verify.ibanLabel }]}
      fields={fields}
      submitLabel={t.sepa.verify.submit}
      post={post}
      onSubmit={(event) => {
        event.preventDefault();
        post.mutate({ path: sepaVerifyPath(fields.values.iban ?? '') });
      }}
    />
  );
}

/** One titled sub-form under a rail panel: its heading, its note
 *  and the form itself — the shape the SEPA statement-match form
 *  and the Gulf bank-terms form share; the caller's fields and
 *  buttons are the form's children and its result renders after
 *  the sub-form, in the caller. */
function SubForm({
  title,
  note,
  onSubmit,
  children,
}: {
  title: string;
  note?: string;
  onSubmit: (event: SubmitEvent) => void;
  children: ReactNode;
}) {
  return (
    <>
      <h3>{title}</h3>
      {note ? <p className="text-sm text-muted">{note}</p> : null}
      <form onSubmit={onSubmit}>{children}</form>
    </>
  );
}

function SepaMatch({ scope }: { scope: FiatScope }) {
  const t = text.fiatRails;
  const fields = useFieldValues();
  const [expectations, setExpectations] = useState<{ invoiceId: string; amountMinor: string }[]>([
    { invoiceId: '', amountMinor: '' },
  ]);
  const post = useFiatRailPost<FiatSepaMatchResult, FiatSepaMatchRequest>();
  const setExpectation = (index: number, field: 'invoiceId' | 'amountMinor', value: string) =>
    setExpectations((prev) => prev.map((item, i) => (i === index ? { ...item, [field]: value } : item)));
  return (
    <>
      <SubForm
        title={t.sepa.match.title}
        note={t.sepa.match.sub}
        onSubmit={(event) => {
          event.preventDefault();
          post.mutate({
            path: sepaMatchPath(scope),
            body: {
              xml: fields.values.xml ?? '',
              kind: fields.values.kind ?? 'camt053',
              expectations: expectations.map((item) => ({
                invoiceId: item.invoiceId,
                amountMinor: Number(item.amountMinor),
              })),
            },
          });
        }}
      >
        <FieldInputs
          specs={[
            { name: 'xml', label: t.sepa.match.xmlLabel, kind: 'textarea', rows: 6 },
            {
              name: 'kind',
              label: t.sepa.match.kindLabel,
              kind: 'select',
              options: [
                { value: 'camt053', label: 'camt053' },
                { value: 'camt052', label: 'camt052' },
              ],
            },
          ]}
          values={fields.values}
          onChange={fields.onChange}
        />
        {expectations.map((expectation, index) => (
          <div key={index}>
            {(
              [
                { field: 'invoiceId', label: t.sepa.match.expectationLabel },
                { field: 'amountMinor', label: t.sepa.match.expectationAmountLabel },
              ] as const
            ).map((cell) => (
              <FormField key={cell.field} label={cell.label}>
                <Input
                  aria-label={cell.label}
                  value={expectation[cell.field]}
                  onChange={(e) => setExpectation(index, cell.field, e.target.value)}
                />
              </FormField>
            ))}
          </div>
        ))}
        <Button
          type="button"
          onClick={() => setExpectations((prev) => [...prev, { invoiceId: '', amountMinor: '' }])}
        >
          {t.sepa.match.addExpectation}
        </Button>{' '}
        <Button type="submit">{t.sepa.match.submit}</Button>
      </SubForm>
      {post.isError ? (
        <p role="alert" className="font-bold text-danger">
          {fill(t.actionFailed, { message: post.error?.message ?? '' })}
        </p>
      ) : null}
      {post.data ? (
        <div>
          {post.data.confirmed.length === 0 ? (
            <p className="text-sm text-muted">{t.sepa.match.results.noneConfirmed}</p>
          ) : (
            post.data.confirmed.map((entry) => (
              <p key={entry.invoiceId} className="text-sm">
                {fill(t.sepa.match.results.confirmedLine, {
                  invoiceId: entry.invoiceId,
                  amount: String(entry.amountMinor),
                  currency: entry.currency,
                  source: entry.confirmationSource,
                })}
              </p>
            ))
          )}
          {post.data.reviewQueue.length === 0 ? (
            <p className="text-sm text-muted">{t.sepa.match.results.noneReview}</p>
          ) : (
            post.data.reviewQueue.map((entry, index) => (
              <p key={index} className="text-sm text-muted">
                {fill(t.sepa.match.results.reviewLine, { reason: entry.reason })}
              </p>
            ))
          )}
        </div>
      ) : null}
    </>
  );
}

function GulfBankTerms({ scope, rail }: { scope: FiatScope; rail: string }) {
  const t = text.fiatRails;
  const post = useFiatRailPost<FiatRailRegistration>();
  const onSubmit = (event: SubmitEvent) => {
    event.preventDefault();
    post.mutate({ path: gulfBankTermsPath(scope), body: { rail } });
  };
  return (
    <>
      <SubForm title={t.gulf.bankTerms.title} note={t.gulf.bankTerms.note} onSubmit={onSubmit}>
        <Button type="submit">{t.gulf.bankTerms.submit}</Button>
      </SubForm>
      <ActionResult isError={post.isError} errorMessage={post.error?.message} data={post.data} />
    </>
  );
}
