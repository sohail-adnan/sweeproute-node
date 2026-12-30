import type { ReactNode } from 'react';
import { cn } from '../../lib/utils';

// The standard data table (DESIGN rule 3). Columns are declared by the
// page; the table owns the shape — token hairlines, muted headers,
// tabular numbers. An empty rows array renders the caller's empty
// state instead of a bare table.
export interface DataColumn<T> {
  key: string;
  header: string;
  render: (row: T) => ReactNode;
  align?: 'left' | 'right';
}

export interface DataTableProps<T> {
  columns: Array<DataColumn<T>>;
  rows: T[];
  rowKey: (row: T) => string;
  empty?: ReactNode;
}

export function DataTable<T>({ columns, rows, rowKey, empty }: DataTableProps<T>) {
  if (rows.length === 0 && empty) return <>{empty}</>;
  return (
    <div className="overflow-x-auto">
      <table className="num w-full border-collapse text-left">
        <thead>
          <tr>
            {columns.map((col) => (
              <th
                key={col.key}
                className={cn('border-b border-line py-2 pr-3 text-sm font-bold text-muted', col.align === 'right' && 'text-right')}
              >
                {col.header}
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {rows.map((row) => (
            <tr key={rowKey(row)}>
              {columns.map((col) => (
                <td key={col.key} className={cn('border-b border-line py-3 pr-3 align-top', col.align === 'right' && 'text-right')}>
                  {col.render(row)}
                </td>
              ))}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}
