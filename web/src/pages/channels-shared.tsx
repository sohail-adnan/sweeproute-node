import type { ReactNode } from 'react';
import { DataTable, type DataColumn } from '../components/ui/data-table';
import { EmptyState } from '../components/ui/empty-state';
import { ReadState } from '../components/ui/read-state';
import { text } from '../config/text';
import { QuerySectionState } from './integrations-shared';
import { readStatus } from './wallet-registry-shared';

// Shared pieces of the Channels screen (story N7): the read
// state bound to this screen's own load-failure line, through
// the one section-state shape the Integrations console defined
// over the shared screens' modules — reused, never cloned —
// and the read table both Channels lists render through: the
// shared read state over the shared data table, with the
// caller's columns, rows and empty line.

export { RowShell } from './fiat-rails-shared';

/** The read state of one channels section: the shared
 *  section state with this screen's load-failure line. */
export function ChannelsSectionState({
  query,
  isEmpty,
  emptyMessage,
}: {
  query: { isLoading: boolean; isError: boolean; error: { message: string } | null };
  isEmpty: boolean;
  emptyMessage: string;
}) {
  return (
    <QuerySectionState
      query={query}
      isEmpty={isEmpty}
      emptyMessage={emptyMessage}
      loadFailedText={text.channels.head.loadFailed}
    />
  );
}

/** One Channels list: the shared read state, then — once the
 *  read has answered — the shared data table with the
 *  caller's columns and rows, or its empty line when the node
 *  served no rows. */
export function ChannelsReadTable<T extends { id: string }>({
  query,
  columns,
  rows,
  emptyMessage,
}: {
  query: { data?: unknown; isLoading: boolean; isError: boolean; error: { message: string } | null };
  columns: Array<DataColumn<T>>;
  rows: T[];
  emptyMessage: string;
}) {
  return (
    <>
      <ReadState
        status={readStatus(query)}
        loadingText={text.common.loading}
        loadFailedText={text.channels.head.loadFailed}
        errorMessage={query.error?.message}
      />
      {query.data ? (
        // The header words wrap anywhere too (the .wrap-anywhere
        // scope wraps a table's header cells as well as its text):
        // six columns on a phone otherwise keep the table at the
        // headers' minimum width.
        <div className="wrap-anywhere">
          <DataTable
            columns={columns.map((col) => ({
              ...col,
              // Long served values (mail addresses, template names,
              // timestamps, failure categories) wrap anywhere, as the
              // standard .wrap-anywhere utility prescribes — otherwise
              // the table's minimum content width overflows a phone.
              render: (row: T) => <span className="wrap-anywhere">{col.render(row)}</span>,
            }))}
            rows={rows}
            rowKey={(row) => row.id}
            empty={<EmptyState message={emptyMessage} />}
          />
        </div>
      ) : null}
    </>
  );
}

/** One Channels table column: its key, its header from the
 *  text table, and the cell it renders for one row. */
export function channelsColumn<T>(
  key: string,
  header: string,
  render: (row: T) => ReactNode,
  align?: 'left' | 'right',
): DataColumn<T> {
  return align ? { key, header, render, align } : { key, header, render };
}
