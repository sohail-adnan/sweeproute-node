import { useState } from 'react';
import type {
  GmailConnectResponse,
  GmailConnection,
  GmailConnectionResponse,
  GmailConnectionsResponse,
} from '../lib/api/types';
import {
  gmailOperatorAllowlistPath,
  gmailOperatorConnectPath,
  gmailOperatorDisconnectPath,
  gmailProjectAllowlistPath,
  gmailProjectConnectPath,
  gmailProjectDisconnectPath,
  useChannelsPost,
  useChannelsPut,
  useGmailConnections,
  useGmailOperatorConnection,
  useGmailProjectConnection,
} from '../lib/api/hooks';
import { ActionRefusal, MutedLine, ProjectPickerGate, SpecForm, TextLine, specsFrom, useActiveProjects, useFieldValues } from './form-shared';
import { ResultLine } from './integrations-shared';
import { ChannelsReadTable, ChannelsSectionState, RowShell } from './channels-shared';
import { type DataColumn } from '../components/ui/data-table';
import { Button, MutationButton } from '../components/ui/button';
import { Panel } from '../components/ui/panel';
import { fill, text } from '../config/text';

// The Gmail panels of the Channels screen (story N7): the
// operator's own connection in the tenant scope, his read-only
// oversight list of every connection in the tenant, and one
// merchant's connection inside his own project scope. The two
// scopes render through the one connection panel below — the
// scopes differ only in the routes they name. Every state
// renders exactly as the node serves it: the served shape
// carries no token value and no secret reference, and this
// screen shows none. The operator edits only his own
// allowlist; a merchant's allowlist is edited in the
// merchant's scope, never from the oversight list.

interface GmailScopePaths {
  connect: string;
  disconnect: string;
  allowlist: string;
}

const OPERATOR_PATHS: GmailScopePaths = {
  connect: gmailOperatorConnectPath,
  disconnect: gmailOperatorDisconnectPath,
  allowlist: gmailOperatorAllowlistPath,
};

function projectPaths(projectId: string): GmailScopePaths {
  return {
    connect: gmailProjectConnectPath(projectId),
    disconnect: gmailProjectDisconnectPath(projectId),
    allowlist: gmailProjectAllowlistPath(projectId),
  };
}

/** One scope's connection: its served state, the connect and
 *  disconnect actions, and its bank-sender allowlist with the
 *  add and remove writes. A scope with no live connection
 *  reads back as the node's 404 ("no gmail connection"), which
 *  this panel renders as the honest not-connected line plus
 *  the connect action — never as a load failure. */
function GmailConnectionPanel({
  connectionQ,
  paths,
}: {
  connectionQ: {
    data?: GmailConnectionResponse;
    isLoading: boolean;
    isError: boolean;
    error: { message: string } | null;
  };
  paths: GmailScopePaths;
}) {
  const t = text.channels.gmail;
  const connect = useChannelsPost<GmailConnectResponse>();
  const disconnect = useChannelsPost<GmailConnectionResponse, { id: string }>();
  const saveAllowlist = useChannelsPut();
  const fields = useFieldValues();
  const [actionLine, setActionLine] = useState('');
  const [removingIndex, setRemovingIndex] = useState(-1);

  const connection: GmailConnection | undefined = connectionQ.data?.connection;
  const noConnection =
    connectionQ.isError && (connectionQ.error?.message ?? '').includes('no gmail connection');

  const specs = specsFrom([
    ['sender', t.allowlist.senderField],
    ['dkimDomain', t.allowlist.domainField],
  ]);

  /** One scope action button: the connect and disconnect
   *  actions share this one rendering; each call site keeps
   *  only its own mutation call. */
  const scopeAction = (label: string, run: () => void) => (
    <p>
      <Button onClick={run}>{label}</Button>
    </p>
  );

  return (
    <>
      {!noConnection ? (
        <ChannelsSectionState query={connectionQ} isEmpty={false} emptyMessage="" />
      ) : (
        <MutedLine>{t.connection.notConnected}</MutedLine>
      )}
      {connection ? (
        <>
          <TextLine>{fill(t.connection.state.email, { email: connection.emailAddress })}</TextLine>
          <MutedLine>{fill(t.connection.state.status, { status: connection.status })}</MutedLine>
          {[
            connection.lastPolledAt
              ? fill(t.connection.state.lastPolled, { at: connection.lastPolledAt })
              : null,
            connection.lastError ? fill(t.connection.state.lastError, { error: connection.lastError }) : null,
          ]
            .filter((line): line is string => line !== null)
            .map((line) => (
              <MutedLine key={line}>{line}</MutedLine>
            ))}
        </>
      ) : null}

      {scopeAction(t.actions.connect, () =>
        connect.mutate(
          { path: paths.connect },
          {
            onSuccess: (data) => {
              window.location.assign(data.authorizeUrl);
            },
            onError: (error) => setActionLine(fill(text.channels.head.actionFailed, { message: error.message })),
          },
        ),
      )}
      {connection
        ? scopeAction(t.actions.disconnect, () =>
            disconnect.mutate(
              { path: paths.disconnect, body: { id: connection.id } },
              {
                onSuccess: (data) =>
                  setActionLine(fill(t.actions.disconnected, { state: data.connection.status })),
                onError: (error) =>
                  setActionLine(fill(text.channels.head.actionFailed, { message: error.message })),
              },
            ),
          )
        : null}
      <ResultLine message={actionLine} />

      {connection ? (
        <>
          <h3>{t.allowlist.title}</h3>
          <ChannelsSectionState
            query={{ isLoading: false, isError: false, error: null }}
            isEmpty={connection.allowlist.length === 0}
            emptyMessage={t.allowlist.empty}
          />
          {connection.allowlist.map((entry, index) => (
            <RowShell
              key={entry.sender + '|' + entry.dkimDomain}
              label={fill(t.allowlist.line, { sender: entry.sender, domain: entry.dkimDomain })}
              right=""
            >
              <MutationButton
                mutation={{
                  isPending: saveAllowlist.isPending && removingIndex === index,
                  isSuccess: saveAllowlist.isSuccess && removingIndex === index,
                }}
                labels={t.allowlist.removeAction}
                onClick={() => {
                  setRemovingIndex(index);
                  saveAllowlist.mutate({
                    path: paths.allowlist,
                    body: {
                      allowlist: connection.allowlist.filter((_, i) => i !== index),
                    },
                  });
                }}
              >
                {t.allowlist.removeSender}
              </MutationButton>
            </RowShell>
          ))}
          <SpecForm
            title={t.allowlist.addTitle}
            note={t.allowlist.addNote}
            specs={specs}
            fields={fields}
            submitLabel={t.allowlist.addSender}
            mutation={saveAllowlist}
            onSubmit={(event) => {
              event.preventDefault();
              saveAllowlist.mutate({
                path: paths.allowlist,
                body: {
                  allowlist: [
                    ...connection.allowlist,
                    {
                      sender: (fields.values['sender'] ?? '').trim(),
                      dkimDomain: (fields.values['dkimDomain'] ?? '').trim(),
                    },
                  ],
                },
              });
            }}
          />
          {saveAllowlist.isError ? (
            <ActionRefusal
              line={fill(text.channels.head.actionFailed, { message: saveAllowlist.error?.message ?? '' })}
            />
          ) : null}
        </>
      ) : null}
    </>
  );
}

/** The operator's read-only oversight: every Gmail
 *  connection in his tenant, his own and his merchants',
 *  health fields only, exactly as the connections read
 *  serves them. */
function GmailOversightList({
  connectionsQ,
}: {
  connectionsQ: {
    data?: GmailConnectionsResponse;
    isLoading: boolean;
    isError: boolean;
    error: { message: string } | null;
  };
}) {
  const t = text.channels.gmail;
  const connections = connectionsQ.data?.connections ?? [];
  const columnRows = [
    ['email', t.connection.headers.email, (c: GmailConnection) => c.emailAddress],
    ['scope', t.connection.headers.scope, (c: GmailConnection) => c.accountScope],
    ['status', t.connection.headers.status, (c: GmailConnection) => c.status],
    ['connectedAt', t.connection.headers.connectedAt, (c: GmailConnection) => c.createdAt],
  ] as const;
  const columns: Array<DataColumn<GmailConnection>> = columnRows.map(([key, header, render]) => ({
    key,
    header,
    render,
  }));
  return (
    <>
      <h3>{t.connection.listTitle}</h3>
      <ChannelsReadTable
        query={connectionsQ}
        columns={columns}
        rows={connections}
        emptyMessage={t.connection.listEmpty}
      />
    </>
  );
}

/** The operator scope: his own connection, then the read-only
 *  oversight list of every connection in his tenant. */
export function GmailOperatorSection() {
  const t = text.channels.gmail;
  const connectionQ = useGmailOperatorConnection();
  const connectionsQ = useGmailConnections();
  return (
    <Panel title={t.operatorTitle} sub={t.operatorSub}>
      <GmailConnectionPanel connectionQ={connectionQ} paths={OPERATOR_PATHS} />
      <GmailOversightList connectionsQ={connectionsQ} />
    </Panel>
  );
}

/** The merchant scope: pick a project, then that merchant's
 *  own connection inside his own project. */
export function GmailMerchantSection() {
  const t = text.channels.gmail;
  const { projectsQ, projects } = useActiveProjects();
  const [projectId, setProjectId] = useState('');
  const connectionQ = useGmailProjectConnection(projectId);
  return (
    <Panel title={t.merchantTitle} sub={t.merchantSub}>
      <ProjectPickerGate
        projectsQ={projectsQ}
        projects={projects}
        value={projectId}
        onChange={setProjectId}
        label={t.projectLabel}
        emptyLabel={t.projectPickEmpty}
      />
      {projectId ? (
        <GmailConnectionPanel connectionQ={connectionQ} paths={projectPaths(projectId)} />
      ) : (
        <MutedLine>{t.noProject}</MutedLine>
      )}
    </Panel>
  );
}
