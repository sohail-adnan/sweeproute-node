import { fireEvent, render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { OperatorIdField } from './operator-id-field';

describe('OperatorIdField', () => {
  it('renders the named, required operator input and reports edits as values', () => {
    const onChange = vi.fn();
    render(<OperatorIdField label="Operator ID" placeholder="Operator ID from the list" value="op-1" onChange={onChange} />);
    const input = screen.getByLabelText('Operator ID');
    expect(input).toHaveAttribute('name', 'operatorId');
    expect(input).toBeRequired();
    expect(input).toHaveValue('op-1');
    fireEvent.change(input, { target: { value: 'op-2' } });
    expect(onChange).toHaveBeenCalledWith('op-2');
  });
});
