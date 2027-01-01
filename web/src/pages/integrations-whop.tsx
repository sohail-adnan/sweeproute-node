import { useState } from 'react';
import { Button } from '../components/ui/button';
import { Panel } from '../components/ui/panel';
import { fill, text } from '../config/text';
import {
  useIntegrationPost,
  useWhopConnection,
  useWhopLedger,
  useWhopOperatorConnections,
  useWhopOperatorReceipts,
  useWhopPayoutReceipts,
  useWhopSessions,
  whopConnectPath,
  whopDisconnectPath,
  whopRefundPath,
} from '../lib/api/hooks';
import { ActionRefusal, MutedLine, ProjectPickerGate, TextLine, useActiveProjects } from './form-shared';
import type {
  WhopConnectRequest,
  WhopConnectionResponse,
  WhopDisconnectResponse,
  WhopGatewaySession,
  WhopLedgerEvent,
  WhopPayoutReceipt,
  WhopRefundResponse,
} from '../lib/api/types';
import {
  QuerySectionState,
  ResultLine,
  RowShell,
  SectionList,
  SectionListHead,
  ServedFields,
  SpecPostForm,
  fieldSpec,
  useFieldValues,
} from './integrations-shared';

// The Whop section of the Integrations console (story N6): a
// merchant connects his own Whop account to his project, reads
// the connection with its terms disclosure, published fees and
// payout target, reviews his sessions, ledger and payout
// receipts, refunds a paid session, and disconnects. The
// operator's tenant-wide connection list and per-connection
// receipts are read-only oversight. Every state renders exactly
// as the node serves it: Whop's fees are Whop's, shown
// separately; the platform fee is always collected (the fee
// rule panel on the console states it); the payout destination
// is the merchant's own choice and is never a fee condition.

function ReceiptRows({ receipts }: { receipts: WhopPayoutReceipt[] }) {
  const t = text.integrations.whop;
  if (receipts.length === 0) return null;
  return (
    <>
      {receipts.map((receipt) => (
        <RowShell
          key={receipt.id}
          right={receipt.createdAt}
          label={fill(t.receiptLine, { amount: receipt.amountMinor, asset: receipt.asset, network: receipt.network })}
        >
          <MutedLine>{fill(t.receiptTx, { txHash: receipt.txHash })}</MutedLine>
        </RowShell>
      ))}
    </>
  );
}

/** The payout-target panel of the connection view: the served
 *  target (address, asset, network, the registration steps and
 *  warnings, all as served), or the honest none-yet line when
 *  the project has no provisioned wallet. Display only. */
function PayoutTarget({ view }: { view: WhopConnectionResponse }) {
  const t = text.integrations.whop;
  const target = view.payoutTarget;
  return (
    <>
      <h3>{t.payout.title}</h3>
      <p className="text-sm text-muted">{t.payout.sub}</p>
      {target === null ? (
        <MutedLine>{t.payout.none}</MutedLine>
      ) : (
        <>
          <TextLine>{fill(t.payout.address, { address: target.address })}</TextLine>
          {[fill(t.payout.asset, { asset: target.asset }), fill(t.payout.network, { network: target.network })].map(
            (line) => (
              <MutedLine key={line}>{line}</MutedLine>
            ),
          )}
          <p className="text-sm font-bold">{t.payout.stepsTitle}</p>
          {target.steps.map((step) => (
            <MutedLine key={step}>{step}</MutedLine>
          ))}
          {target.warnings.map((warning) => (
            <p key={warning} className="text-sm font-bold text-danger">
              {warning}
            </p>
          ))}
        </>
      )}
    </>
  );
}

function SessionRow({
  session,
  projectId,
  onRefunded,
}: {
  session: WhopGatewaySession;
  projectId: string;
  onRefunded: (message: string) => void;
}) {
  const t = text.integrations.whop;
  const refundable = session.status === 'paid' || session.status === 'dispute_won';
  const refund = useIntegrationPost<WhopRefundResponse, Record<string, unknown>>();
  return (
    <RowShell
      label={fill(t.sessions.line, {
        status: session.status,
        amount: String(session.amountMinor),
        currency: session.currency,
      })}
      right={session.createdAt}
    >
      <ServedFields value={session as unknown as Record<string, unknown>} />
      {refundable ? (
        <Button
          type="button"
          onClick={() =>
            refund.mutate(
              { path: whopRefundPath(projectId, session.id), body: {} },
              {
                onSuccess: (res) =>
                  onRefunded(
                    fill(t.sessions.refundResult, {
                      id: res.session.id,
                      status: res.session.status,
                      total: res.providerRefundedTotalMinor === null ? '' : String(res.providerRefundedTotalMinor),
                    }),
                  ),
                onError: (err) => onRefunded(fill(text.integrations.actionFailed, { message: err.message })),
              },
            )
          }
        >
          {t.sessions.refund}
        </Button>
      ) : null}
    </RowShell>
  );
}

/** One Whop ledger event: its kind and origin line, its time,
 *  and every field the node served for it. */
function LedgerEventRow({ event }: { event: WhopLedgerEvent }) {
  const t = text.integrations.whop;
  return (
    <RowShell label={fill(t.ledgerLine, { kind: event.kind, origin: event.origin })} right={event.createdAt}>
      <ServedFields value={event as unknown as Record<string, unknown>} />
    </RowShell>
  );
}

export function WhopSection() {
  const t = text.integrations.whop;
  const ti = text.integrations;
  const activeProjects = useActiveProjects();
  const [selectedProject, setProjectId] = useState('');
  const projectId = selectedProject || undefined;

  const operatorQ = useWhopOperatorConnections();
  const [operatorConnection, setOperatorConnection] = useState('');
  const operatorReceiptsQ = useWhopOperatorReceipts(operatorConnection || undefined);
  const connectionQ = useWhopConnection(projectId);
  const sessionsQ = useWhopSessions(projectId);
  const ledgerQ = useWhopLedger(projectId);
  const receiptsQ = useWhopPayoutReceipts(projectId);

  const connectFields = useFieldValues();
  const connect = useIntegrationPost<WhopConnectionResponse, WhopConnectRequest>();
  const disconnect = useIntegrationPost<WhopDisconnectResponse, Record<string, unknown>>();
  const [refundMsg, setRefundMsg] = useState('');

  const view = connectionQ.data;
  const sessions = sessionsQ.data?.sessions ?? [];
  const events = ledgerQ.data?.events ?? [];
  const receipts = receiptsQ.data?.receipts ?? [];
  const connections = operatorQ.data?.connections ?? [];

  const connectSpecs = [
    fieldSpec('accountId', t.accountId),
    fieldSpec('apiKeyRef', t.apiKeyRef),
    fieldSpec('webhookSecretRef', t.webhookSecretRef),
    fieldSpec('category', t.categoryField),
    fieldSpec('termsAcknowledged', { label: t.terms }, { kind: 'checkbox' }),
  ];

  return (
    <Panel title={t.panelTitle} sub={t.panelSub}>
      <ProjectPickerGate
        value={selectedProject}
        onChange={setProjectId}
        label={ti.projectLabel}
        emptyLabel={ti.projectPickEmpty}
        {...activeProjects}
      />

      {!projectId ? <p className="text-sm text-muted">{ti.noProject}</p> : null}

      {projectId ? (
        <>
          <h3>{t.connection.title}</h3>
          <QuerySectionState
            query={connectionQ}
            isEmpty={Boolean(view) && view?.connection === null}
            emptyMessage={t.connection.notConnected}
          />
          {view?.connection ? (
            <>
              <p className="text-sm">{fill(t.connection.status, { status: view.connection.status })}</p>
              <p className="text-sm text-muted">{fill(t.connection.account, { accountId: view.connection.accountId })}</p>
              <p className="text-sm text-muted">{fill(t.connection.category, { category: view.connection.category })}</p>
              {view.connection.categoryNote ? (
                <p className="text-sm font-bold text-danger">
                  {fill(t.connection.categoryNote, { note: view.connection.categoryNote })}
                </p>
              ) : null}
            </>
          ) : null}
          {view ? (
            <>
              <h3>{fill(t.disclosureTitle, { version: String(view.disclosureVersion) })}</h3>
              <p className="text-sm text-muted">{view.disclosure}</p>
              <h3>{t.feesTitle}</h3>
              <ServedFields value={view.publishedFees as unknown as Record<string, unknown>} />
              <PayoutTarget view={view} />
            </>
          ) : null}

          <h3>{t.connectTitle}</h3>
          <SpecPostForm
            note={t.connectNote}
            specs={connectSpecs}
            fields={connectFields}
            submitLabel={t.connectSubmit}
            mutation={connect}
            path={whopConnectPath(projectId)}
          >
            <p className="text-sm">{ti.saved}</p>
          </SpecPostForm>
          <Button
            type="button"
            onClick={() => disconnect.mutate({ path: whopDisconnectPath(projectId), body: {} })}
          >
            {t.disconnect}
          </Button>
          {disconnect.data ? (
            <p className="text-sm">{fill(t.disconnected, { state: String(disconnect.data.disconnected) })}</p>
          ) : null}
          {disconnect.isError ? (
            <ActionRefusal line={fill(ti.actionFailed, { message: disconnect.error?.message ?? '' })} />
          ) : null}

          <SectionList
            title={t.sessions.title}
            query={sessionsQ}
            items={sessions}
            emptyMessage={t.sessions.empty}
            renderRow={(session) => (
              <SessionRow session={session} projectId={projectId} onRefunded={setRefundMsg} />
            )}
          />
          <ResultLine message={refundMsg} />

          <SectionList
            title={t.ledgerTitle}
            query={ledgerQ}
            items={events}
            emptyMessage={t.ledgerEmpty}
            renderRow={(event) => <LedgerEventRow event={event} />}
          />

          <SectionListHead title={t.receiptsTitle} query={receiptsQ} isEmpty={receipts.length === 0} emptyMessage={t.receiptsEmpty} />
          <ReceiptRows receipts={receipts} />
        </>
      ) : null}

      <h3>{t.operator.title}</h3>
      <p className="text-sm text-muted">{t.operator.sub}</p>
      <QuerySectionState query={operatorQ} isEmpty={connections.length === 0} emptyMessage={t.operator.empty} />
      {connections.map((connection) => (
        <RowShell
          key={connection.id}
          label={fill(t.operator.line, { accountId: connection.accountId, status: connection.status })}
          right={connection.createdAt}
        >
          <Button type="button" onClick={() => setOperatorConnection(connection.id)}>
            {t.operator.viewReceipts}
          </Button>
        </RowShell>
      ))}
      {operatorConnection ? (
        <>
          <QuerySectionState
            query={operatorReceiptsQ}
            isEmpty={(operatorReceiptsQ.data?.receipts ?? []).length === 0}
            emptyMessage={t.operator.receiptsEmpty}
          />
          <ReceiptRows receipts={operatorReceiptsQ.data?.receipts ?? []} />
        </>
      ) : null}
    </Panel>
  );
}
