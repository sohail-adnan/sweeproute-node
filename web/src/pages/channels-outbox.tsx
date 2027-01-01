import { Panel } from '../components/ui/panel';
import { fill, text } from '../config/text';
import { useEmailOutbox } from '../lib/api/hooks';
import type { EmailOutboxEntry } from '../lib/api/types';
import { ChannelsReadTable, channelsColumn } from './channels-shared';

// The email outbox viewer of the Channels screen (story N7):
// every email the node has queued, newest first, with the
// delivery state the outbox job records on the row, rendered
// through the shared data table. The read route behind this
// panel is new in this story — before it, the outbox table
// had producers and a drain job but no HTTP read at all. The
// viewer is read-only and shows delivery state only: a row's
// parameters are never served, because a password reset row's
// parameters carry the raw reset token.

/** The outcome of one row as the job recorded it: the send
 *  time once sent, otherwise the sanitised failure category
 *  of the last attempt, otherwise nothing yet. */
function outcomeOf(email: EmailOutboxEntry): string {
  const t = text.channels.outbox;
  if (email.sentAt) return fill(t.sentAt, { at: email.sentAt });
  if (email.lastError) return fill(t.lastError, { error: email.lastError });
  return '';
}

export function EmailOutboxSection() {
  const t = text.channels.outbox;
  const outboxQ = useEmailOutbox();
  const emails = outboxQ.data?.emails ?? [];
  const columns = [
    channelsColumn<EmailOutboxEntry>('recipient', t.headers.recipient, (email) => email.recipient),
    channelsColumn<EmailOutboxEntry>('template', t.headers.template, (email) => email.template),
    channelsColumn<EmailOutboxEntry>('status', t.headers.status, (email) => email.status),
    channelsColumn<EmailOutboxEntry>('attempts', t.headers.attempts, (email) => String(email.attempts), 'right'),
    channelsColumn<EmailOutboxEntry>('queued', t.headers.queued, (email) => email.createdAt),
    channelsColumn<EmailOutboxEntry>('outcome', t.headers.outcome, outcomeOf),
  ];
  return (
    <Panel title={t.title} sub={t.sub}>
      <ChannelsReadTable query={outboxQ} columns={columns} rows={emails} emptyMessage={t.empty} />
    </Panel>
  );
}
