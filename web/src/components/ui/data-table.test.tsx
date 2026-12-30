import { render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { DataTable, type DataColumn } from './data-table';
import { EmptyState } from './empty-state';

interface Row {
  id: string;
  name: string;
}

const columns: Array<DataColumn<Row>> = [{ key: 'name', header: 'Name', render: (r) => r.name }];

describe('DataTable', () => {
  it('renders a row per record', () => {
    render(<DataTable columns={columns} rows={[{ id: '1', name: 'First' }]} rowKey={(r) => r.id} />);
    expect(screen.getByText('First')).toBeInTheDocument();
    expect(screen.getByText('Name')).toBeInTheDocument();
  });

  it('renders the empty state instead of a bare table when there are no rows', () => {
    render(
      <DataTable columns={columns} rows={[]} rowKey={(r: Row) => r.id} empty={<EmptyState message="Nothing here yet." />} />,
    );
    expect(screen.getByText('Nothing here yet.')).toBeInTheDocument();
    expect(screen.queryByRole('table')).not.toBeInTheDocument();
  });
});
