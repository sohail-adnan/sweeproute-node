import { useState, type ReactNode } from 'react';
import type { UseMutationResult } from '@tanstack/react-query';
import { Panel } from '../components/ui/panel';
import { Button } from '../components/ui/button';
import { QueryHandoff } from '../components/ui/request-state';
import {
  EXCHANGE_CONVERT_PATH,
  FX_FETCH_PATH,
  SANDBOX_COLLECTIONS_PATH,
  SANDBOX_QUOTE_PATH,
  sandboxSimulateFailurePath,
  useFiatExchangeInfo,
  useFiatFxInfo,
  useFiatRailPost,
  useFiatSandboxCollection,
} from '../lib/api/hooks';
import { fill, text } from '../config/text';
import type {
  FiatFxFetchRequest,
  FiatFxFetchResponse,
  FiatSandboxCollection,
  FiatSandboxCollectionRequest,
  FiatSandboxMoneyRequest,
  FiatSandboxQuote,
} from '../lib/api/types';
import { MutedLine, ServedFields } from './fiat-rails-shared';
import { ActionRefusal, SpecForm, collectBody, fieldSpec, specsFrom, useFieldValues, type FieldSpec } from './form-shared';

// The exchange, FX and sandbox sections of the Fiat rails
// console (packet E2) — the sibling surface of the N5 rails, on
// the same page, through the same machinery: the shared field
// forms (form-shared), the shared mutation factory and bare GET
// (fiat-rails hooks), the shared skeleton handoff (micro-
// interaction 1: skeleton in the shape of the content, crossfade over the handoff duration token
// crossfade) for every read, and every string from the central
// text record. Three honesty rules are pinned here:
// - The exchange leg is parked: the section renders the node's
//   served status and parked reason verbatim, and a conversion
//   attempt renders the node's refusal — never a conversion.
// - The sandbox is a test ledger: every sandbox panel carries
//   the sandbox badge, a collection renders only as pending or
//   simulated_failure (the ledger's whole vocabulary), and no
//   line calls a sandbox record collected, confirmed or settled.
// - No fee is worked out here: the quote's fee is the node's
//   served feeMinor, rendered as served. The fee law of the
//   rails (no confirmation unless the $1 + 1% pull succeeded,
//   failures held in fee_owed) is untouched by these sections —
//   the sandbox ledger confirms nothing, so there is no
//   confirmation here for the law to gate.

type LabCall<Req> = {
  vars: { path: string; body?: Req };
  onSuccess?: (data: never) => void;
};

/** One lab write form: the shared spec form over one shared
 *  mutation, with the node's refusal rendered the console's way
 *  under it. The caller names the call its fields build (path,
 *  body, and any success step) and renders the served answer as
 *  children. */
function LabPostForm<Res, Req>({
  title,
  note,
  specs,
  submitLabel,
  post,
  makeCall,
  children,
}: {
  title: string;
  note?: string;
  specs: FieldSpec[];
  submitLabel: string;
  post: UseMutationResult<Res, Error, { path: string; body?: Req }>;
  makeCall: (values: Record<string, string>) => LabCall<Req>;
  children?: ReactNode;
}) {
  const fields = useFieldValues();
  return (
    <SpecForm
      title={title}
      note={note}
      specs={specs}
      fields={fields}
      submitLabel={submitLabel}
      mutation={post}
      onSubmit={(event) => {
        event.preventDefault();
        const call = makeCall(fields.values);
        post.mutate(call.vars, call.onSuccess ? { onSuccess: call.onSuccess as (data: Res) => void } : undefined);
      }}
    >
      {post.isError ? (
        <ActionRefusal line={fill(text.fiatRails.actionFailed, { message: post.error?.message ?? '' })} />
      ) : null}
      {children}
    </SpecForm>
  );
}

/** One lab read through the shared skeleton handoff, with the
 *  console's loading and failure wording fixed once here. */
function InfoHandoff({
  query,
  children,
}: {
  query: { data?: unknown; isLoading: boolean; isError: boolean; error: { message: string } | null };
  children: ReactNode;
}) {
  return (
    <QueryHandoff query={query} loadFailedText={text.fiatRails.loadFailed} loadingLabel={text.common.loading} rows={2}>
      {children}
    </QueryHandoff>
  );
}

function yesNo(value: boolean): string {
  const t = text.fiatRails.lab.exchange;
  return value ? t.yes : t.no;
}

/** The exchange section: the served adapter status (environments,
 *  live flag, client flag, parked reason — all verbatim) and the
 *  conversion attempt, whose only possible answer today is the
 *  node's refusal with the parked reason. */
export function ExchangeSection() {
  const t = text.fiatRails.lab.exchange;
  const infoQ = useFiatExchangeInfo();
  const convert = useFiatRailPost<Record<string, unknown>, Record<string, never>>();
  const info = infoQ.data;
  return (
    <Panel title={t.panelTitle} sub={t.panelSub}>
      <InfoHandoff query={infoQ}>
        {info
          ? [
              fill(t.status.environments, { environments: info.environments.join(', ') }),
              fill(t.status.liveEnvironment, { state: yesNo(info.liveEnvironment) }),
              fill(t.status.clientConfigured, { state: yesNo(info.clientConfigured) }),
              fill(t.status.parked, { reason: info.liveSandbox }),
            ].map((line) => <MutedLine key={line}>{line}</MutedLine>)
          : null}
      </InfoHandoff>
      <LabPostForm
          title={t.convert.title}
          note={t.convert.note}
          specs={[]}
          submitLabel={t.convert.submit}
          post={convert}
          makeCall={() => ({ vars: { path: EXCHANGE_CONVERT_PATH } })}
      >
        {convert.data ? <ServedFields value={convert.data} /> : null}
      </LabPostForm>
    </Panel>
  );
}

/** The FX section: the served provider list with attributions,
 *  and the rate fetch whose stored rates render exactly as
 *  served (rate strings untouched). */
export function FxSection() {
  const t = text.fiatRails.lab.fx;
  const infoQ = useFiatFxInfo();
  const fetchPost = useFiatRailPost<FiatFxFetchResponse, FiatFxFetchRequest>();
  const providers = infoQ.data?.providers ?? [];
  const specs: FieldSpec[] = [
    {
      name: 'provider',
      label: t.provider.label,
      kind: 'select',
      options: providers.map((provider) => ({ value: provider.name, label: provider.name })),
    },
    fieldSpec('base', t.base),
  ];
  const makeFetchCall = (values: Record<string, string>) => ({
    vars: {
      path: FX_FETCH_PATH,
      // The provider select shows its first served option before
      // any change (the shared input's own default), so an
      // untouched select submits that provider, never an empty
      // name the node refuses.
      body: { provider: values.provider ?? providers[0]?.name ?? '', base: (values.base ?? '').trim() },
    },
  });
  return (
    <Panel title={t.panelTitle} sub={t.panelSub}>
      <InfoHandoff query={infoQ}>
        {infoQ.data && providers.length === 0 ? <MutedLine>{t.empty}</MutedLine> : null}
        {providers.map((provider) => (
          <div key={provider.name}>
            <MutedLine>{fill(t.served.providerLine, { name: provider.name, attribution: provider.attribution })}</MutedLine>
            <MutedLine>{fill(t.served.keyRequired, { state: provider.keyRequired ? t.served.yes : t.served.no })}</MutedLine>
          </div>
        ))}
      </InfoHandoff>
      <LabPostForm
          title={t.fetch.title}
          specs={specs}
          submitLabel={t.fetch.submit}
          post={fetchPost}
          makeCall={makeFetchCall}
      >
        {fetchPost.data && fetchPost.data.stored.length === 0 ? <MutedLine>{t.stored.empty}</MutedLine> : null}
        {(fetchPost.data?.stored ?? []).map((rate) => (
          <MutedLine key={rate.rateRef}>
            {fill(t.stored.line, {
              rateRef: rate.rateRef,
              provider: rate.provider,
              base: rate.base,
              quote: rate.quote,
              rate: rate.rate,
              rateDate: rate.rateDate,
            })}
          </MutedLine>
        ))}
      </LabPostForm>
    </Panel>
  );
}

// The money fields reuse the console's one label for each field
// (the rail instruction and account label records) with the
// sandbox record's own placeholders.
const MONEY_SPECS: FieldSpec[] = specsFrom([
  [
    'amountMinor',
    { label: text.fiatRails.instructionFieldLabels.amountMinor, placeholder: text.fiatRails.lab.sandbox.amountPlaceholder },
    { kind: 'number' },
  ],
  [
    'currency',
    { label: text.fiatRails.accountFieldLabels.currency, placeholder: text.fiatRails.lab.sandbox.currencyPlaceholder },
    {},
  ],
]);

/** One sandbox collection, rendered in the ledger's own words:
 *  the sandbox badge line, the amount as served, the state as
 *  served, and the note that matches that state — pending is a
 *  test record only, simulated_failure is a recorded test
 *  outcome. Neither note ever says collected or confirmed. */
export function SandboxCollectionView({ collection }: { collection: FiatSandboxCollection }) {
  const t = text.fiatRails.lab.sandbox;
  return (
    <div>
      <p className="text-sm font-bold">{t.badge}</p>
      <MutedLine>
        {fill(t.record.line, {
          id: collection.id,
          amount: String(collection.amountMinor),
          currency: collection.currency,
          sandbox: String(collection.sandbox),
        })}
      </MutedLine>
      <MutedLine>{fill(t.record.state, { state: collection.status })}</MutedLine>
      {collection.status === 'pending' ? <MutedLine>{t.record.pendingNote}</MutedLine> : null}
      {collection.status === 'simulated_failure' ? <MutedLine>{t.record.failedNote}</MutedLine> : null}
    </div>
  );
}

/** The sandbox section: the quote form (fee rendered from the
 *  served feeMinor only), the collection create form, the
 *  collection lookup, and the simulate-failure control for the
 *  collection currently shown. */
export function SandboxSection() {
  const t = text.fiatRails.lab.sandbox;
  const lookupFields = useFieldValues();
  const [lookupId, setLookupId] = useState('');
  const quote = useFiatRailPost<FiatSandboxQuote, FiatSandboxMoneyRequest>();
  const create = useFiatRailPost<FiatSandboxCollection, FiatSandboxCollectionRequest>();
  const simulate = useFiatRailPost<FiatSandboxCollection, Record<string, never>>();
  const lookupQ = useFiatSandboxCollection(lookupId);
  // The collection currently shown: the last one this section
  // created or simulated a failure for, else the looked-up one.
  // A fresh lookup clears the acted-on record so a stale result
  // never stands in for the record the operator asked for.
  const [acted, setActed] = useState<FiatSandboxCollection | undefined>(undefined);
  const shown = acted ?? lookupQ.data;
  const createSpecs: FieldSpec[] = [fieldSpec('id', t.id), ...MONEY_SPECS];
  const makeCreateCall = (values: Record<string, string>) => ({
    vars: {
      path: SANDBOX_COLLECTIONS_PATH,
      body: collectBody(createSpecs, values) as unknown as FiatSandboxCollectionRequest,
    },
    onSuccess: (data: never) => setActed(data as FiatSandboxCollection),
  });
  const makeQuoteCall = (values: Record<string, string>) => ({
    vars: {
      path: SANDBOX_QUOTE_PATH,
      body: collectBody(MONEY_SPECS, values) as unknown as FiatSandboxMoneyRequest,
    },
  });
  return (
    <Panel title={t.panelTitle} sub={t.panelSub}>
      <p className="text-sm font-bold">{t.badge}</p>
      <LabPostForm
        title={t.quote.title}
        specs={MONEY_SPECS}
        submitLabel={t.quote.submit}
        post={quote}
        makeCall={makeQuoteCall}
      >
        {quote.data ? (
          <MutedLine>
            {fill(t.quote.line, {
              amount: String(quote.data.amountMinor),
              currency: quote.data.currency,
              fee: String(quote.data.feeMinor),
            })}
          </MutedLine>
        ) : null}
      </LabPostForm>

      <LabPostForm
        title={t.create.title}
        specs={createSpecs}
        submitLabel={t.create.submit}
        post={create}
        makeCall={makeCreateCall}
      />

      <SpecForm
        title={t.lookup.title}
        specs={[fieldSpec('id', t.lookupId)]}
        fields={lookupFields}
        submitLabel={t.lookup.submit}
        onSubmit={(event) => {
          event.preventDefault();
          setActed(undefined);
          setLookupId((lookupFields.values.id ?? '').trim());
        }}
      />

      {lookupId !== '' ? (
        <QueryHandoff query={lookupQ} loadFailedText={text.fiatRails.loadFailed} loadingLabel={text.common.loading} rows={1}>
          {null}
        </QueryHandoff>
      ) : null}
      {shown ? <SandboxCollectionView collection={shown} /> : null}
      {shown && shown.status === 'pending' ? (
        <>
          {simulate.isError ? (
            <ActionRefusal line={fill(text.fiatRails.actionFailed, { message: simulate.error?.message ?? '' })} />
          ) : null}
          <Button
            type="button"
            onClick={() =>
              simulate.mutate(
                { path: sandboxSimulateFailurePath(shown.id) },
                { onSuccess: (data) => setActed(data) },
              )
            }
          >
            {t.simulate.submit}
          </Button>
        </>
      ) : null}
    </Panel>
  );
}
