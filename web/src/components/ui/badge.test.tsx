import { render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { Badge, statusTone } from './badge';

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
