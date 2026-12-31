import { fireEvent, render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { ProjectPicker } from './project-picker';
import type { Project } from '../../lib/api/types';

// The shared merchant picker (Gate 6 extraction for story N4): it
// renders the projects it is given as the select's options, shows
// the no-project option when there are none, and reports the
// operator's choice through onChange.
const PROJECTS: Project[] = [
  {
    id: 'p1',
    name: 'Acme Store',
    recipientAddress: '0x4444444444444444444444444444444444444444',
    feePayerMode: 'merchant_absorbs',
    webhookUrl: null,
    operatorFeeBps: 200,
    disabledAt: null,
  },
  {
    id: 'p2',
    name: 'Second Store',
    recipientAddress: '0x5555555555555555555555555555555555555555',
    feePayerMode: 'customer_pays',
    webhookUrl: null,
    operatorFeeBps: 0,
    disabledAt: null,
  },
];

describe('ProjectPicker', () => {
  it('renders one option per project and reports a change', () => {
    const onChange = vi.fn();
    render(
      <ProjectPicker label="Merchant" noProjectOption="No active merchant yet." projects={PROJECTS} value="p1" onChange={onChange} />,
    );
    const select = screen.getByLabelText('Merchant');
    expect(screen.getByRole('option', { name: 'Acme Store' })).toBeInTheDocument();
    expect(screen.getByRole('option', { name: 'Second Store' })).toBeInTheDocument();
    fireEvent.change(select, { target: { value: 'p2' } });
    expect(onChange).toHaveBeenCalledWith('p2');
  });

  it('shows the no-project option when there are no projects', () => {
    render(<ProjectPicker label="Merchant" noProjectOption="No active merchant yet." projects={[]} value="" onChange={() => {}} />);
    expect(screen.getByRole('option', { name: 'No active merchant yet.' })).toBeInTheDocument();
  });
});
