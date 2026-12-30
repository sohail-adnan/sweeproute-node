import { render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { Badge, StatusBadge, statusTone } from './badge';

describe('Badge', () => {
  it('maps statuses to tones', () => {
    expect(statusTone('complete')).toBe('ok');
    expect(statusTone('pending')).toBe('pending');
    expect(statusTone('failed')).toBe('err');
    expect(statusTone('anything-else')).toBe('neutral');
  });

  it('renders the ok tone with token classes', () => {
    render(<Badge tone="ok">Complete</Badge>);
    const badge = screen.getByText('Complete');
    expect(badge.className).toContain('bg-ok-bg');
    expect(badge.className).toContain('text-ok');
  });
});

describe('StatusBadge (the retired statusBadge port, packet F2)', () => {
  it('maps the retired tone sets in full', () => {
    for (const s of ['complete', 'confirmed', 'swept', 'delivered', 'live']) {
      expect(statusTone(s)).toBe('ok');
    }
    for (const s of ['failed', 'expired', 'cancelled']) {
      expect(statusTone(s)).toBe('err');
    }
    for (const s of ['pending', 'scanning', 'confirming', 'queued', 'submitted']) {
      expect(statusTone(s)).toBe('pending');
    }
    expect(statusTone('planned')).toBe('neutral');
  });

  it('renders the retired plain-English labels', () => {
    render(<StatusBadge status="complete" />);
    expect(screen.getByText('Paid')).toBeInTheDocument();
    render(<StatusBadge status="scanning" />);
    expect(screen.getByText('Watching')).toBeInTheDocument();
    render(<StatusBadge status="submission_unknown" />);
    expect(screen.getByText('Check needed')).toBeInTheDocument();
  });

  it('shows an unlisted word with underscores as spaces, and Unknown for empty', () => {
    render(<StatusBadge status="partially_paid" />);
    expect(screen.getByText('partially paid')).toBeInTheDocument();
    render(<StatusBadge status="" />);
    expect(screen.getByText('Unknown')).toBeInTheDocument();
  });
});
