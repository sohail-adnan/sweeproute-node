import { useState, type ReactNode } from 'react';
import { Button } from '../components/ui/button';
import { Panel } from '../components/ui/panel';
import { fill, text } from '../config/text';
import {
  useCardOnrampSession,
  useIntegrationPost,
  useOnrampOperatorSession,
  useOnrampProjectSession,
} from '../lib/api/hooks';
import type {
  CardOnrampConfigRequest,
  CardOnrampConfigResponse,
  CardOnrampCreateSessionRequest,
  CardOnrampSimpleSession,
  OnrampEmbedSession,
} from '../lib/api/types';
import { MutedLine, OptionSelect, ProjectPickerGate, TextLine, useActiveProjects } from './form-shared';
import {
  IntegrationFields,
  QuerySectionState,
  ServedFields,
  SpecPostForm,
  fieldSpec,
  useFieldValues,
  type FieldSpec,
} from './integrations-shared';

// The card on-ramp sections of the Integrations console
// (story N6): the sandbox provider configuration and session
// create/read of src/api/card_onramp.rs, and the embedded
// on-ramp session reads of src/api/onramp_embed.rs in operator
// scope and in one project's merchant scope. Secrets go to the
// node in the config request only and are never served back;
// the config answer shows the provider identifier, environment
// and base address only. An embed session renders its claim
// state honestly: the provider's claim is a claim, arrival is
// confirmed on chain by the watcher, and a settled-but-
// unarrived session is flagged, never shown as delivered.

function SimpleSessionView({ session }: { session: CardOnrampSimpleSession }) {
  return (
    <>
      <TextLine>{fill(text.integrations.cardOnramp.sessionStatus, { status: session.status })}</TextLine>
      <MutedLine>
        {fill(text.integrations.cardOnramp.sessionAmount, {
          amount: String(session.amountCents),
          currency: session.currency,
        })}
      </MutedLine>
    </>
  );
}

/** One read-by-identifier lookup: its field form and, once a
 *  lookup has been made, the read's state line and the caller's
 *  rendering of the served session under it. Nothing of the
 *  result renders before the first lookup. */
function ReadLookup({
  specs,
  fields,
  submitLabel,
  onLookup,
  show,
  query,
  children,
}: {
  specs: FieldSpec[];
  fields: ReturnType<typeof useFieldValues>;
  submitLabel: string;
  onLookup: () => void;
  show: boolean;
  query: { isLoading: boolean; isError: boolean; error: { message: string } | null };
  children: ReactNode;
}) {
  return (
    <>
      <form
        onSubmit={(event) => {
          event.preventDefault();
          onLookup();
        }}
      >
        <IntegrationFields specs={specs} values={fields.values} onChange={fields.onChange} />
        <Button type="submit">{submitLabel}</Button>
      </form>
      {show ? (
        <>
          <QuerySectionState query={query} isEmpty={false} emptyMessage="" />
          {children}
        </>
      ) : null}
    </>
  );
}

export function CardOnrampSection() {
  const t = text.integrations.cardOnramp;
  const configFields = useFieldValues();
  const createFields = useFieldValues();
  const readFields = useFieldValues();
  const [readId, setReadId] = useState('');
  const config = useIntegrationPost<CardOnrampConfigResponse, CardOnrampConfigRequest>();
  const create = useIntegrationPost<CardOnrampSimpleSession, CardOnrampCreateSessionRequest>();
  const readQ = useCardOnrampSession(readId || undefined);

  const configSpecs = [
    fieldSpec('providerId', t.providerId),
    fieldSpec('environment', t.environment),
    fieldSpec('providerBaseUrl', t.providerBaseUrl),
    fieldSpec('webhookSecret', t.webhookSecret, { kind: 'password' }),
    fieldSpec('apiKey', t.apiKey, { kind: 'password' }),
  ];
  const createSpecs = [
    fieldSpec('id', t.sessionIdField),
    fieldSpec('amountCents', t.amountCents, { kind: 'number' }),
    fieldSpec('currency', t.currency),
  ];
  const readSpecs = [fieldSpec('id', t.sessionIdField)];

  return (
    <Panel title={t.panelTitle} sub={t.panelSub}>
      <h3>{t.configTitle}</h3>
      <SpecPostForm
        note={t.configNote}
        specs={configSpecs}
        fields={configFields}
        submitLabel={t.configSubmit}
        mutation={config}
        path="/api/card-onramp/config"
      >
        {config.data ? (
          <>
            <ServedFields value={config.data as unknown as Record<string, unknown>} />
            <p className="text-sm">{fill(t.configuredLine, { state: String(config.data.configured) })}</p>
          </>
        ) : null}
      </SpecPostForm>

      <h3>{t.createTitle}</h3>
      <SpecPostForm
        specs={createSpecs}
        fields={createFields}
        submitLabel={t.createSubmit}
        mutation={create}
        path="/api/card-onramp/sessions"
      >
        {create.data ? <SimpleSessionView session={create.data} /> : null}
      </SpecPostForm>

      <h3>{t.readTitle}</h3>
      <ReadLookup
        specs={readSpecs}
        fields={readFields}
        submitLabel={t.readSubmit}
        onLookup={() => setReadId(readFields.values.id ?? '')}
        show={Boolean(readId)}
        query={readQ}
      >
        {readQ.data ? <SimpleSessionView session={readQ.data} /> : null}
      </ReadLookup>
    </Panel>
  );
}

/** One embed session, rendered as served, with its claim state
 *  pinned: a claim mismatch and a settled-but-unarrived session
 *  are flagged in the danger style, and arrival shows confirmed
 *  only when the node served it confirmed. */
function EmbedSessionView({ session }: { session: OnrampEmbedSession }) {
  const t = text.integrations.onrampEmbed;
  return (
    <>
      <TextLine>{fill(t.status, { status: session.status })}</TextLine>
      <MutedLine>{fill(t.provider, { provider: session.provider })}</MutedLine>
      <MutedLine>
        {fill(t.fiat, { amount: String(session.fiatAmountMinor), currency: session.fiatCurrency })}
      </MutedLine>
      <MutedLine>{fill(t.expected, { amount: session.expectedCryptoMinor })}</MutedLine>
      {session.deliveredCryptoMinor !== null ? (
        <MutedLine>{fill(t.delivered, { amount: session.deliveredCryptoMinor })}</MutedLine>
      ) : null}
      {session.providerClaimedMinor !== null ? (
        <MutedLine>{fill(t.claimed, { amount: session.providerClaimedMinor })}</MutedLine>
      ) : null}
      {session.claimMismatch ? <p className="text-sm font-bold text-danger">{t.claimMismatch}</p> : null}
      {session.arrivalConfirmed ? (
        <MutedLine>{t.arrival.confirmed}</MutedLine>
      ) : (
        <MutedLine>{t.arrival.pending}</MutedLine>
      )}
      {session.settledUnarrived ? <p className="text-sm font-bold text-danger">{t.arrival.settledUnarrived}</p> : null}
      <MutedLine>{fill(t.feeBearer, { bearer: session.feeBearer })}</MutedLine>
      <ServedFields value={session as unknown as Record<string, unknown>} />
    </>
  );
}

export function OnrampEmbedSection() {
  const t = text.integrations.onrampEmbed;
  const ti = text.integrations;
  const { projectsQ, projects } = useActiveProjects();
  const [scope, setScope] = useState('operator');
  const [projectId, setProjectId] = useState('');
  const fields = useFieldValues();
  const [lookup, setLookup] = useState<{ sessionId: string; projectId: string; scope: string } | null>(null);
  const operatorQ = useOnrampOperatorSession(lookup?.scope === 'operator' ? lookup.sessionId : undefined);
  const projectQ = useOnrampProjectSession(
    lookup?.scope === 'project' ? lookup.projectId : undefined,
    lookup?.scope === 'project' ? lookup.sessionId : undefined,
  );
  const activeQ = lookup?.scope === 'project' ? projectQ : operatorQ;
  const specs = [fieldSpec('sessionId', t.sessionIdField)];

  return (
    <Panel title={t.panelTitle} sub={t.panelSub}>
      <OptionSelect
        label={t.scopeLabel}
        value={scope}
        onChange={setScope}
        options={[
          { value: 'operator', label: t.scopeOperator },
          { value: 'project', label: t.scopeProject },
        ]}
      />
      {scope === 'project' ? (
        <ProjectPickerGate
          projectsQ={projectsQ}
          projects={projects}
          value={projectId}
          onChange={setProjectId}
          label={ti.projectLabel}
          emptyLabel={ti.projectPickEmpty}
        />
      ) : null}
      <ReadLookup
        specs={specs}
        fields={fields}
        submitLabel={t.readSubmit}
        onLookup={() => setLookup({ sessionId: fields.values.sessionId ?? '', projectId, scope })}
        show={Boolean(lookup)}
        query={activeQ}
      >
        {activeQ.data ? <EmbedSessionView session={activeQ.data} /> : null}
      </ReadLookup>
    </Panel>
  );
}
